//! Encodes a wit-bindgen core module into a WASM component.
//!
//! Usage: `componentize <core.wasm> <out.component.wasm>`

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: componentize <core.wasm> <out.component.wasm>");
        return ExitCode::FAILURE;
    }
    let module = match std::fs::read(&args[1]) {
        Ok(module) => module,
        Err(error) => {
            eprintln!("read {}: {error}", args[1]);
            return ExitCode::FAILURE;
        }
    };
    let mut encoder = wit_component::ComponentEncoder::default();
    if let Err(error) = encoder.module(&module) {
        eprintln!("decode core module and embedded metadata: {error}");
        return ExitCode::FAILURE;
    }
    encoder.validate(true);
    let component = match encoder.encode() {
        Ok(component) => component,
        Err(error) => {
            eprintln!("encode component: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = std::fs::write(&args[2], &component) {
        eprintln!("write {}: {error}", args[2]);
        return ExitCode::FAILURE;
    }
    println!("{} -> {} ({} bytes)", args[1], args[2], component.len());
    ExitCode::SUCCESS
}
