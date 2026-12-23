// TypeScript tests of maps: values that are options (`map_get` gives a nested option), key order,
// and older versions used after newer ones.
import * as m from "./map_options.ts";

function eq(got: string, want: string): void {
  if (got !== want) throw new Error(`got ${got}, want ${want}`);
}

eq(
  m.toSexpMain(m.parseMain("a 1 b zz \u{1F600} \uFFFD \u00E9 a")),
  '#((Map ("a" None) ("b" None) ("zz" None) ("\u00E9" None) ("\uFFFD" None) ("\u{1F600}" None)) (Some None) (Some None))',
);
eq(m.toSexpMain(m.parseMain("a 2 zz 3 a 4")), '#((Map ("a" (Some 4)) ("zz" (Some 3))) (Some (Some 4)) (Some (Some 3)))');
eq(m.toSexpMain(m.parseMain("")), "#((Map) None None)");

// Persistence: every version keeps its contents, whichever was used last
const v0 = new m.PersistentMap<string, bigint | null>();
const v1 = v0.set("a", 1n);
const v2 = v1.set("b", null);
const v3 = v2.remove("a");
const show = (x: m.PersistentMap<string, bigint | null>) => m.toSexp(x);
eq(show(v3), '(Map ("b" None))');
eq(show(v1), '(Map ("a" 1))');
eq(show(v2), '(Map ("a" 1) ("b" None))');
eq(show(v0), "(Map)");
eq(show(v3), '(Map ("b" None))');
eq(String(v2.has("b") && v2.get("b") === null && !v1.has("b") && v3.size === 1), "true");
process.stdout.write("ok\n");
