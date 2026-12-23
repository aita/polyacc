import growth.Growth;

import java.lang.management.ManagementFactory;
import java.nio.file.Files;
import java.nio.file.Path;

public class Main {
    static double clock() {
        return ManagementFactory.getThreadMXBean().getCurrentThreadCpuTime() / 1e9;
    }

    static String text(String[] f, int n) {
        StringBuilder b = new StringBuilder();
        for (int k = 0; k < 5; k++) {
            for (int i = 0; i < (k % 2 == 1 ? n : 1); i++) {
                b.append(f[4 + k].replace("@", Integer.toString(i)).replace('~', '\n'));
            }
        }
        return b.toString();
    }

    static double cost(String[] f, int n) {
        String s = text(f, n);
        double t = clock();
        switch (f[1]) {
            case "items" -> {
                var r = Growth.tryParseItems(s);
                if (f[2].equals("1")) {
                    r.errors().forEach(Object::toString);
                    r.value().ifPresent(Growth::toSexp);
                }
            }
            case "names" -> Growth.tryParseNames(s);
            case "ints" -> Growth.tryParseInts(s);
            case "turned" -> Growth.tryParseTurned(s);
            default -> Growth.tryParseLetters(s);
        }
        return clock() - t;
    }

    public static void main(String[] args) throws Exception {
        for (String line : Files.readAllLines(Path.of(args[0]))) {
            String[] f = line.split("\t", -1);
            int n = Integer.parseInt(f[9]);
            // (The first runs of anything are slow)
            double one = Math.min(cost(f, n), cost(f, n));
            while (one < 0.01 && n < Integer.parseInt(f[3])) {
                n *= 2;
                one = Math.min(cost(f, n), cost(f, n));
            }
            System.out.println(f[0] + "\t" + n + "\t" + one + "\t" + cost(f, 8 * n));
        }
    }
}
