pub(super) const MAIN: &str = r#"package dev.blackhole.orbit;

import java.util.Scanner;

/**
 * Um pequeno começo. Um universo de possibilidades.
 * Arquivo de exemplo — salve uma cópia para trabalhar.
 */
public class Main {

    public static void main(String[] args) {
        var scanner = new Scanner(System.in);
        var greeter = new Greeter("Black Hole");

        System.out.println(greeter.welcome());
        System.out.print("Como você se chama? ");

        String name = scanner.nextLine();
        System.out.printf("Bem-vindo à sua órbita, %s!%n", name);

        scanner.close();
    }
}
"#;

pub(super) const POM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
    <modelVersion>4.0.0</modelVersion>

    <groupId>dev.blackhole</groupId>
    <artifactId>orbit-demo</artifactId>
    <version>1.0.0-SNAPSHOT</version>

    <properties>
        <maven.compiler.release>21</maven.compiler.release>
        <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
    </properties>
</project>
"#;

pub(super) const GREETER: &str = r#"package dev.blackhole.orbit;

public record Greeter(String workspace) {

    public String welcome() {
        return "Sua próxima ideia começa em " + workspace + ".";
    }
}
"#;

pub(super) fn sample_text(name: &str) -> &'static str {
    match name {
        "Main.java" => MAIN,
        "pom.xml" => POM,
        _ => GREETER,
    }
}
