//! The last of the test programs (cargo runs them by name): it says what the tests skipped for want
//! of tools. The tests also say so as they go, once per program. `POLYPACT_REQUIRE` makes a missing tool a
//! failure, of the tests that need it and of this one.

mod common;

#[test]
fn skipped() {
    let lost: Vec<(&str, String)> = common::TOOLS.iter().filter_map(|t| common::missing(t.0).map(|why| (t.0, why))).collect();
    let lines: Vec<String> = lost.iter().map(|(tool, why)| format!("  {} ({}): {}", tool, common::describe(tool), why)).collect();
    if lost.is_empty() {
        common::say("every tool was there, nothing was skipped");
    } else {
        common::say(&format!("SKIPPED, for want of tools:\n{}\n(POLYPACT_REQUIRE=all makes this a failure)", lines.join("\n")));
    }
    // (`required` also rejects a name it does not know)
    let required: Vec<&str> = common::TOOLS.iter().filter(|t| common::required(t.0)).map(|t| t.0).collect();
    let required: Vec<&str> = lost.iter().map(|t| t.0).filter(|t| required.contains(t)).collect();
    assert!(required.is_empty(), "POLYPACT_REQUIRE lists tools that are missing: {}", required.join(", "));
}
