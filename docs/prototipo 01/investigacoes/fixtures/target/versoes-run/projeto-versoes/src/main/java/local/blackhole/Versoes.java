package local.blackhole;

import java.util.Scanner;

public class Versoes {
    public static void main(String[] args) throws Exception {
        System.out.println("PRONTA " + ProcessHandle.current().pid());
        String linha = new Scanner(System.in).nextLine();
        System.out.println("ENTRADA=" + linha);
        System.out.println("VERSAO=" + Class.forName("local.blackhole.Alvo").getField("VALOR").get(null));
        new Scanner(System.in).nextLine();
    }
}
