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

    static final Growth.ParseOptions ALL = new Growth.ParseOptions().maxErrors(Integer.MAX_VALUE).maxDepth(Integer.MAX_VALUE);

    static void parse(String kind, String s, boolean all) {
        switch (kind) {
            case "items" -> {
                var v = Growth.parseItems(s, ALL);
                if (all) {
                    Growth.toSexp(v);
                }
            }
            case "names" -> Growth.parseNames(s, ALL);
            case "ints" -> Growth.parseInts(s, ALL);
            case "turned" -> Growth.parseTurned(s, ALL);
            default -> Growth.parseLetters(s, ALL);
        }
    }

    static double cost(String[] f, int n) {
        String s = text(f, n);
        double t = clock();
        boolean all = f[2].equals("1");
        try {
            parse(f[1], s, all);
        } catch (Growth.ParseError e) {
            if (all) {
                e.errors().forEach(Object::toString);
                if (e.hasValue()) {
                    Growth.toSexp(e.value());
                }
            }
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
