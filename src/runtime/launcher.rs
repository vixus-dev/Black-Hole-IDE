use super::build::quote_argfile_path;
use super::coordinator::{SharedState, fail_instance, get_instance_handle, push_event};
use super::jdk::{configure_child_command, jvm_safe_path};
use super::output::decode_utf8_prefix;
use super::process_job::RunningInstanceHandle;
#[cfg(windows)]
use super::process_job::win_job;
use super::types::{
    JdkInfo, ProjectKey, RunInstanceId, RunState, RuntimeEvent, SnapshotSummary, StreamKind,
    WakeCallback,
};
use super::workspace::session_hidden_root;
use crate::documents::same_file_path;
use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const BLACK_HOLE_LAUNCHER_SOURCE: &str = r#"import java.io.FilterInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.net.InetAddress;
import java.net.Socket;

public final class __BlackHoleLauncher {
    private static volatile OutputStream signalOut;

    private static void sendSignal(int b) {
        OutputStream out = signalOut;
        if (out != null) {
            try {
                out.write(b);
                out.flush();
            } catch (IOException ignored) {
            }
        }
    }

    private static final class TrackedInputStream extends FilterInputStream {
        TrackedInputStream(InputStream in) {
            super(in);
        }

        @Override
        public int read() throws IOException {
            boolean waiting = false;
            try {
                if (in.available() == 0) {
                    System.out.flush();
                    System.err.flush();
                    waiting = true;
                    sendSignal('W');
                }
                return super.read();
            } finally {
                if (waiting) {
                    sendSignal('R');
                }
            }
        }

        @Override
        public int read(byte[] b, int off, int len) throws IOException {
            if (len == 0) {
                return 0;
            }
            boolean waiting = false;
            try {
                if (in.available() == 0) {
                    System.out.flush();
                    System.err.flush();
                    waiting = true;
                    sendSignal('W');
                }
                return super.read(b, off, len);
            } finally {
                if (waiting) {
                    sendSignal('R');
                }
            }
        }
    }

    public static void main(String[] args) throws Throwable {
        if (args.length == 0) {
            return;
        }
        String targetClass = args[0];
        String[] targetArgs = new String[args.length - 1];
        System.arraycopy(args, 1, targetArgs, 0, targetArgs.length);

        Socket socket = null;
        String portProp = System.getProperty("blackhole.stdin.port");
        if (portProp != null && !portProp.isEmpty()) {
            try {
                int port = Integer.parseInt(portProp);
                socket = new Socket(InetAddress.getLoopbackAddress(), port);
                socket.setTcpNoDelay(true);
                signalOut = socket.getOutputStream();
                System.setIn(new TrackedInputStream(System.in));
            } catch (Throwable ignored) {
            }
        }

        try {
            Class<?> cls = Class.forName(targetClass);
            Method mainMethod;
            try {
                mainMethod = cls.getDeclaredMethod("main", String[].class);
                mainMethod.setAccessible(true);
                Object receiver = Modifier.isStatic(mainMethod.getModifiers())
                    ? null
                    : cls.getDeclaredConstructor().newInstance();
                mainMethod.invoke(receiver, (Object) targetArgs);
            } catch (NoSuchMethodException e) {
                mainMethod = cls.getDeclaredMethod("main");
                mainMethod.setAccessible(true);
                Object receiver = Modifier.isStatic(mainMethod.getModifiers())
                    ? null
                    : cls.getDeclaredConstructor().newInstance();
                mainMethod.invoke(receiver);
            }
        } catch (InvocationTargetException e) {
            throw e.getCause() != null ? e.getCause() : e;
        } finally {
            if (socket != null) {
                try {
                    socket.close();
                } catch (IOException ignored) {
                }
            }
        }
    }
}
"#;

static LAUNCHER_COMPILE_LOCK: Mutex<()> = Mutex::new(());

fn ensure_stdin_tracker_launcher(jdk: &JdkInfo) -> Option<PathBuf> {
    let _guard = LAUNCHER_COMPILE_LOCK.lock().ok()?;
    let root = session_hidden_root()
        .ok()?
        .join("launcher")
        .join(format!("jdk-{}", jdk.major_version));
    let classes_dir = root.join("classes");
    let class_file = classes_dir.join("__BlackHoleLauncher.class");
    if class_file.is_file() {
        return Some(jvm_safe_path(&classes_dir));
    }
    fs::create_dir_all(&classes_dir).ok()?;
    let src_file = root.join("__BlackHoleLauncher.java");
    fs::write(&src_file, BLACK_HOLE_LAUNCHER_SOURCE.as_bytes()).ok()?;

    let mut cmd = Command::new(&jdk.javac_bin);
    configure_child_command(&mut cmd);
    cmd.args(["-encoding", "UTF-8", "-d"])
        .arg(jvm_safe_path(&classes_dir))
        .arg(jvm_safe_path(&src_file))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = cmd.status().ok()?;
    if status.success() && class_file.is_file() {
        Some(jvm_safe_path(&classes_dir))
    } else {
        None
    }
}

fn spawn_stdin_signal_listener(
    listener: TcpListener,
    instance_id: RunInstanceId,
    handle: Arc<RunningInstanceHandle>,
    shared: Arc<Mutex<SharedState>>,
    waker: WakeCallback,
) {
    thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        let deadline = Instant::now() + Duration::from_secs(10);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break Some(stream),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    let done = handle.stopped_by_user.load(Ordering::SeqCst)
                        || handle.timing.lock().ok().is_some_and(|t| t.is_finished())
                        || Instant::now() >= deadline;
                    if done {
                        break None;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break None,
            }
        };
        let Some(mut stream) = stream else {
            return;
        };
        let _ = stream.set_nonblocking(false);
        let mut buf = [0u8; 64];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    for &byte in &buf[..n] {
                        let waiting = match byte {
                            b'W' => Some(true),
                            b'R' => Some(false),
                            _ => None,
                        };
                        if let Some(waiting) = waiting {
                            let changed = handle
                                .timing
                                .lock()
                                .ok()
                                .is_some_and(|mut t| t.set_waiting_for_input(waiting));
                            if changed {
                                push_event(
                                    &shared,
                                    &waker,
                                    RuntimeEvent::InputWaitChanged {
                                        instance_id,
                                        waiting,
                                    },
                                );
                            }
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let changed = handle
            .timing
            .lock()
            .ok()
            .is_some_and(|mut t| t.set_waiting_for_input(false));
        if changed {
            push_event(
                &shared,
                &waker,
                RuntimeEvent::InputWaitChanged {
                    instance_id,
                    waiting: false,
                },
            );
        }
    });
}

pub(super) fn spawn_java_instance(
    instance_id: RunInstanceId,
    jdk: &JdkInfo,
    snapshot: SnapshotSummary,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    let Some(handle) = get_instance_handle(shared, instance_id) else {
        return;
    };
    if handle.stopped_by_user.load(Ordering::SeqCst) {
        return;
    }

    let mut cmd = Command::new(&jdk.java_bin);
    configure_child_command(&mut cmd);
    let working_dir = match &snapshot.project_key {
        ProjectKey::Directory(dir) if dir.is_dir() => jvm_safe_path(dir),
        _ => snapshot
            .classes_dir
            .parent()
            .map(jvm_safe_path)
            .unwrap_or_else(|| snapshot.classes_dir.clone()),
    };

    let launcher_dir = ensure_stdin_tracker_launcher(jdk);
    let signal_listener = if launcher_dir.is_some() {
        TcpListener::bind("127.0.0.1:0").ok()
    } else {
        None
    };

    cmd.current_dir(&working_dir).args([
        "-Dfile.encoding=UTF-8",
        "-Dstdout.encoding=UTF-8",
        "-Dstderr.encoding=UTF-8",
        "-Dstdin.encoding=UTF-8",
        "-Dsun.stdout.encoding=UTF-8",
        "-Dsun.stderr.encoding=UTF-8",
    ]);

    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut cp_parts = Vec::with_capacity(2 + snapshot.extra_classpath.len());
    let mut seen_cp: Vec<PathBuf> = Vec::with_capacity(2 + snapshot.extra_classpath.len());
    let classes_safe = jvm_safe_path(&snapshot.classes_dir);
    cp_parts.push(classes_safe.display().to_string());
    seen_cp.push(classes_safe);
    for entry in &snapshot.extra_classpath {
        let safe = jvm_safe_path(entry);
        if !seen_cp
            .iter()
            .any(|existing| same_file_path(existing, &safe))
        {
            cp_parts.push(safe.display().to_string());
            seen_cp.push(safe);
        }
    }

    let use_launcher = if let (Some(launcher_classes), Some(listener)) =
        (&launcher_dir, &signal_listener)
        && let Ok(addr) = listener.local_addr()
    {
        let launcher_safe = jvm_safe_path(launcher_classes);
        if !seen_cp
            .iter()
            .any(|existing| same_file_path(existing, &launcher_safe))
        {
            cp_parts.push(launcher_safe.display().to_string());
            seen_cp.push(launcher_safe);
        }
        Some(addr.port())
    } else {
        None
    };

    let full_classpath = cp_parts.join(sep);

    // Usa @argfile quando o classpath é extenso (ex.: projetos Maven com muitos JARs),
    // evitando o limite de comprimento de linha de comando do Windows e mantendo o projeto limpo.
    let cp_argfile = if full_classpath.len() > 2048 || !snapshot.extra_classpath.is_empty() {
        session_hidden_root().ok().and_then(|session_root| {
            let argfiles_dir = session_root.join("argfiles");
            fs::create_dir_all(&argfiles_dir).ok()?;
            let argfile = argfiles_dir.join(format!("java-cp-{instance_id}.args"));
            let quoted = quote_argfile_path(Path::new(&full_classpath)).ok()?;
            let content = format!("-cp {quoted}\n");
            fs::write(&argfile, content.as_bytes()).ok()?;
            Some(jvm_safe_path(&argfile))
        })
    } else {
        None
    };

    if let Some(port) = use_launcher {
        cmd.arg(format!("-Dblackhole.stdin.port={port}"));
        if let Some(argfile) = &cp_argfile {
            cmd.arg(format!("@{}", argfile.display()));
        } else {
            cmd.arg("-cp").arg(&full_classpath);
        }
        cmd.arg("__BlackHoleLauncher").arg(&snapshot.main_class);
    } else {
        if let Some(argfile) = &cp_argfile {
            cmd.arg(format!("@{}", argfile.display()));
        } else {
            cmd.arg("-cp").arg(&full_classpath);
        }
        cmd.arg(&snapshot.main_class);
    }

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            fail_instance(
                instance_id,
                format!("Não foi possível iniciar a JVM: {error}."),
                shared,
                waker,
            );
            return;
        }
    };

    let pid = child.id();
    handle.pid.store(pid, Ordering::SeqCst);
    if let Ok(mut timing) = handle.timing.lock() {
        timing.mark_started();
    }

    if let Some(listener) = signal_listener {
        spawn_stdin_signal_listener(
            listener,
            instance_id,
            Arc::clone(&handle),
            Arc::clone(shared),
            Arc::clone(waker),
        );
    }

    #[cfg(windows)]
    {
        let attached_job = win_job::ProcessJob::attach(&child);
        if let Ok(mut job_guard) = handle.job.lock() {
            *job_guard = attached_job;
        }
    }

    if let Ok(mut out) = handle.output.lock() {
        out.push_line(
            StreamKind::System,
            format!(
                "Processo Java iniciado: {} (Build #{}, PID {pid})",
                snapshot.main_class, snapshot.build_number
            ),
        );
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdin = child.stdin.take();

    if let Ok(mut stdin_guard) = handle.stdin.lock() {
        *stdin_guard = stdin;
    }
    if let Ok(mut state_guard) = handle.state.lock() {
        *state_guard = RunState::Running { pid };
    }

    if handle.stopped_by_user.load(Ordering::SeqCst) {
        handle.stop();
        let _ = child.kill();
        let _ = child.wait();
        return;
    }

    push_event(
        shared,
        waker,
        RuntimeEvent::InstanceStarted {
            instance_id,
            snapshot,
            pid,
        },
    );
    push_event(
        shared,
        waker,
        RuntimeEvent::StateChanged {
            instance_id,
            state: RunState::Running { pid },
        },
    );

    let out_reader = stdout.map(|stream| {
        let handle_clone = Arc::clone(&handle);
        let shared_clone = Arc::clone(shared);
        let waker_clone = Arc::clone(waker);
        thread::spawn(move || {
            read_stream_chunks(
                stream,
                StreamKind::Stdout,
                instance_id,
                &handle_clone,
                &shared_clone,
                &waker_clone,
            );
        })
    });

    let err_reader = stderr.map(|stream| {
        let handle_clone = Arc::clone(&handle);
        let shared_clone = Arc::clone(shared);
        let waker_clone = Arc::clone(waker);
        thread::spawn(move || {
            read_stream_chunks(
                stream,
                StreamKind::Stderr,
                instance_id,
                &handle_clone,
                &shared_clone,
                &waker_clone,
            );
        })
    });

    let handle_wait = Arc::clone(&handle);
    let shared_wait = Arc::clone(shared);
    let waker_wait = Arc::clone(waker);
    thread::spawn(move || {
        let wait_result = child.wait();
        if let Ok(mut timing) = handle_wait.timing.lock() {
            timing.mark_finished();
        }
        if let Some(join) = out_reader {
            let _ = join.join();
        }
        if let Some(join) = err_reader {
            let _ = join.join();
        }
        if let Ok(mut stdin_guard) = handle_wait.stdin.lock() {
            *stdin_guard = None;
        }
        if handle_wait.stopped_by_user.load(Ordering::SeqCst) {
            if let Ok(mut st) = handle_wait.state.lock() {
                *st = RunState::StoppedByUser;
            }
            push_event(
                &shared_wait,
                &waker_wait,
                RuntimeEvent::StateChanged {
                    instance_id,
                    state: RunState::StoppedByUser,
                },
            );
            return;
        }
        let final_state = match wait_result {
            Ok(status) => {
                let code = status.code().unwrap_or(-1);
                if let Ok(mut out) = handle_wait.output.lock() {
                    out.push_line(
                        StreamKind::System,
                        format!("Processo finalizado com código {code}."),
                    );
                }
                RunState::Exited { code }
            }
            Err(error) => RunState::Failed {
                reason: format!("Erro ao aguardar término do processo Java: {error}."),
            },
        };
        if let Ok(mut st) = handle_wait.state.lock() {
            *st = final_state.clone();
        }
        push_event(
            &shared_wait,
            &waker_wait,
            RuntimeEvent::StateChanged {
                instance_id,
                state: final_state,
            },
        );
    });
}

fn read_stream_chunks<R: Read>(
    mut reader: R,
    stream: StreamKind,
    instance_id: RunInstanceId,
    handle: &Arc<RunningInstanceHandle>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    let mut buf = [0u8; 16 * 1024];
    let mut pending: Vec<u8> = Vec::with_capacity(16 * 1024);

    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                if !pending.is_empty() {
                    let flushed = String::from_utf8_lossy(&pending);
                    if let Ok(mut out) = handle.output.lock() {
                        out.push_chunk(stream, &flushed);
                    }
                    push_event(shared, waker, RuntimeEvent::OutputUpdated { instance_id });
                }
                break;
            }
            Ok(n) => {
                pending.extend_from_slice(&buf[..n]);
                let decoded = decode_utf8_prefix(&mut pending);
                if !decoded.is_empty() {
                    if let Ok(mut out) = handle.output.lock() {
                        out.push_chunk(stream, &decoded);
                    }
                    push_event(shared, waker, RuntimeEvent::OutputUpdated { instance_id });
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}
