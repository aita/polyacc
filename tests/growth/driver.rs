mod growth;

extern "C" {
    // CPU time (Rust's library has none)
    fn clock() -> std::ffi::c_long;
}

/// What `clock` counts in a second: microseconds, or milliseconds on Windows (where it is the time
/// that has passed)
const CLOCKS_PER_SEC: f64 = if cfg!(windows) { 1e3 } else { 1e6 };

fn text(f: &[&str], n: usize) -> String {
    let piece = |k: usize, i: usize| f[4 + k].replace('@', &i.to_string()).replace('~', "\n");
    (0..5).flat_map(|k| (0..if k % 2 == 1 { n } else { 1 }).map(move |i| (k, i))).map(|(k, i)| piece(k, i)).collect()
}

fn cost(f: &[&str], n: usize) -> f64 {
    let s = text(f, n);
    let t = unsafe { clock() };
    {
        let a = growth::Arena::new();
        let all = growth::ParseOptions { max_errors: usize::MAX, max_depth: usize::MAX, ..Default::default() };
        match f[1] {
            "items" => {
                let r = all.parse_items(&a, &s);
                if f[2] == "1" {
                    let len: usize = r.errors.iter().map(|e| e.to_string().len()).sum();
                    std::hint::black_box(len);
                    if let Some(v) = r.value {
                        std::hint::black_box(growth::to_sexp(&growth::to_owned(v)));
                    }
                }
            }
            "names" => drop(all.parse_names(&a, &s)),
            "ints" => drop(all.parse_ints(&a, &s)),
            "turned" => drop(all.parse_turned(&a, &s)),
            _ => drop(all.parse_letters(&a, &s)),
        }
    }
    (unsafe { clock() } - t) as f64 / CLOCKS_PER_SEC
}

fn main() {
    for line in std::fs::read_to_string(std::env::args().last().unwrap()).unwrap().lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let mut n: usize = f[9].parse().unwrap();
        let mut one = cost(&f, n);
        while one < 0.005 && n < f[3].parse().unwrap() {
            n *= 2;
            one = cost(&f, n);
        }
        println!("{}\t{}\t{}\t{}", f[0], n, one, cost(&f, 8 * n));
    }
}
