//! A WASI test component driven by request/response pairs encoded by the host SDK.
#![forbid(unsafe_code)]
use std::io::{Read, Write};

fn frame(reader: &mut impl Read) -> Option<Vec<u8>> {
    let mut len = [0; 4];
    reader.read_exact(&mut len).ok()?;
    let mut bytes = vec![0; u32::from_le_bytes(len) as usize];
    reader.read_exact(&mut bytes).unwrap();
    Some(bytes)
}

fn main() {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    while let Some(request) = frame(&mut input) {
        let mut pairs = &include_bytes!(env!("PROBE_FRAMES"))[..];
        loop {
            let key = frame(&mut pairs).unwrap();
            let reply = frame(&mut pairs).unwrap();
            if key == request {
                // Withhold the reply and block reading another request.
                if !reply.is_empty() {
                    output.write_all(&(reply.len() as u32).to_le_bytes()).unwrap();
                    output.write_all(&reply).unwrap();
                    output.flush().unwrap();
                }
                break;
            }
        }
    }
}
