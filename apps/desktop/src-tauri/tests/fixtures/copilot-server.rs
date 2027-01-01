// Compiled by the Copilot tests into a native, dependency-free stand-in.
use std::io::{self, BufRead, Read, Write};
use std::{env, fs};

fn main() {
    let home = env::var_os("COPILOT_HOME").expect("fixture folder");
    let home = std::path::Path::new(&home);
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    for id in 1..=2 {
        let Ok(expected) = fs::read(home.join(format!("request-{id}"))) else {
            break;
        };
        let mut header = String::new();
        input.read_line(&mut header).expect("length header");
        assert_eq!(header, format!("Content-Length: {}\r\n", expected.len()));
        header.clear();
        input.read_line(&mut header).expect("header terminator");
        assert_eq!(header, "\r\n");
        let mut actual = vec![0; expected.len()];
        input.read_exact(&mut actual).expect("complete request");
        assert_eq!(actual, expected, "request {id}");
        fs::write(home.join(format!("validated-{id}")), []).unwrap();
        let reply = fs::read(home.join(format!("reply-{id}"))).unwrap();
        output.write_all(&reply).unwrap();
        output.flush().unwrap();
    }
    // The real server stays open until the client closes stdin.
    assert_eq!(input.read(&mut [0]).unwrap(), 0, "unexpected extra request");
}
