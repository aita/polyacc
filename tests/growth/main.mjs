import { readFileSync } from "node:fs";
import * as growth from "./growth.ts";

const clock = () => {
  const u = process.cpuUsage();
  return (u.user + u.system) / 1e6;
};

function text(f, n) {
  const out = [];
  for (let k = 0; k < 5; k++) {
    for (let i = 0; i < (k % 2 ? n : 1); i++) out.push(f[4 + k].replaceAll("@", String(i)).replaceAll("~", "\n"));
  }
  return out.join("");
}

const parse = {
  items: growth.tryParseItems,
  names: growth.tryParseNames,
  ints: growth.tryParseInts,
  turned: growth.tryParseTurned,
  letters: growth.tryParseLetters,
};

function cost(f, n) {
  const s = text(f, n);
  const t = clock();
  const r = parse[f[1]](s);
  if (f[1] === "items" && f[2] === "1") {
    for (const e of r.errors) String(e);
    if (r.accepted) growth.toSexpItems(r.value);
  }
  return clock() - t;
}

for (const line of readFileSync(process.argv[2], "utf8").split("\n")) {
  if (!line) continue;
  const f = line.split("\t");
  let n = Number(f[9]);
  // (The first run of anything compiles it)
  const twice = () => Math.min(cost(f, n), cost(f, n));
  let one = twice();
  while (one < 0.01 && n < Number(f[3])) {
    n *= 2;
    one = twice();
  }
  console.log([f[0], n, one, cost(f, 8 * n)].join("\t"));
}
