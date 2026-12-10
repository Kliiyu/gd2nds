//! Parse .gd files given on the command line and print one line per file
//! that fails, for checking the parser against real code.

fn main() {
    let mut ok = 0;
    let mut failed = 0;
    let mut unreadable = 0;
    for path in std::env::args().skip(1) {
        let src = match std::fs::read_to_string(&path) {
            Ok(src) => src,
            Err(e) => {
                unreadable += 1;
                println!("{path}: can't read: {e}");
                continue;
            }
        };
        match gd2nds_gdscript::parser::parse(&src) {
            Ok(_) => ok += 1,
            Err(e) => {
                failed += 1;
                println!("{}", e.render(&path));
            }
        }
    }
    println!("{ok} parsed, {failed} failed, {unreadable} unreadable");
}
