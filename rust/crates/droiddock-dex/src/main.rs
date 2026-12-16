//! apkrun: proof-of-concept core for a from-zero Android app runtime.
//!
//! Slice 1 (this binary): load a real DEX produced by d8, execute its methods with
//! our own interpreter, and route host services through our own system layer.
//! No Android framework, no graphics, no window.

mod dex;
mod interp;
mod sys;

use interp::{Value, Vm};
use std::process::ExitCode;
use sys::{HostSys, Sys};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let path = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "probe/classes.dex".to_string());

    println!("apkrun slice 1: DEX load + interpret + host shim");
    println!("host: {}", HostSys::new().name());
    println!("dex:  {path}");

    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };

    let dex = match dex::Dex::parse(&bytes) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("dex parse failed: {e}");
            return ExitCode::FAILURE;
        }
    };

    println!(
        "header: version {} file_size {} strings {} types {} protos {} methods {} classes {}",
        String::from_utf8_lossy(&bytes[4..7]),
        bytes.len(),
        dex.string_ids.len(),
        dex.type_ids.len(),
        dex.proto_ids.len(),
        dex.method_ids.len(),
        dex.class_defs.len()
    );

    let class = match dex.find_class("LProbe;") {
        Some(c) => c,
        None => {
            eprintln!("LProbe; not found in this dex");
            return ExitCode::FAILURE;
        }
    };
    let methods = dex.class_methods(class);
    println!("LProbe; methods: {}", methods.len());
    for m in &methods {
        let (_, name, proto) = dex.method_name(m.method_idx);
        let has_code = if m.code_off != 0 { "code" } else { "no-code" };
        println!("  {name}{proto}  {has_code}");
    }

    let vm = Vm::new(&dex);
    let mut failures = 0;

    let cases: [(&str, &str, &str, Vec<Value>, Value); 6] = [
        ("answer", "()I", "", vec![], Value::Int(42)),
        ("add", "(II)I", "", vec![Value::Int(2), Value::Int(3)], Value::Int(5)),
        ("mul", "(II)I", "", vec![Value::Int(6), Value::Int(7)], Value::Int(42)),
        (
            "greet",
            "()Ljava/lang/String;",
            "",
            vec![],
            Value::Obj("hello from dex".to_string()),
        ),
        ("sumTo", "(I)I", "", vec![Value::Int(10)], Value::Int(55)),
        ("sumTo", "(I)I", "", vec![Value::Int(100)], Value::Int(5050)),
    ];

    println!("\nexecution:");
    for (name, proto, _, args, expect) in cases.iter() {
        match vm.method_idx("LProbe;", name, proto) {
            None => {
                println!("  SKIP {name}{proto} (not in dex)");
            }
            Some(idx) => match vm.invoke(idx, args) {
                Ok(got) => {
                    let ok = got == *expect;
                    if !ok {
                        failures += 1;
                    }
                    println!(
                        "  {} {name}{proto} args={args:?} -> {got:?} (expected {expect:?})",
                        if ok { "PASS" } else { "FAIL" }
                    );
                }
                Err(e) => {
                    failures += 1;
                    println!("  FAIL {name}{proto} -> error: {e}");
                }
            },
        }
    }

    // Host shim proof: allocate, write, re-protect, read back, free.
    println!("\nhost shim:");
    let sys = HostSys::new();
    match sys.alloc_rw(4096) {
        Ok(p) => {
            unsafe {
                std::ptr::write_bytes(p, 0x5a, 4096);
            }
            let ok = unsafe { std::ptr::read_volatile(p.add(4095)) } == 0x5a;
            let prot = sys.protect(p, 4096, true, false);
            let first = unsafe { std::ptr::read_volatile(p) };
            sys.free(p, 4096);
            println!(
                "  {} alloc_rw + write + protect(exec) + free (verify byte {:#x}, first byte {:#x}, protect {:?})",
                if ok && prot.is_ok() { "PASS" } else { "FAIL" },
                0x5a,
                first,
                prot
            );
            if !(ok && prot.is_ok()) {
                failures += 1;
            }
        }
        Err(e) => {
            failures += 1;
            println!("  FAIL alloc_rw: {e}");
        }
    }

    let t0 = sys.monotonic_ns();
    let t1 = sys.monotonic_ns();
    println!("  {} monotonic clock advances ({} ns)", if t1 > t0 { "PASS" } else { "FAIL" }, t1 - t0);
    if t1 <= t0 {
        failures += 1;
    }

    sys.write_out(b"  PASS write_out reaches stdout\n");

    println!("\ninterpreter steps executed: {}", vm.steps.get());
    if failures == 0 {
        println!("\nRESULT: all checks passed");
        ExitCode::SUCCESS
    } else {
        println!("\nRESULT: {failures} check(s) failed");
        ExitCode::FAILURE
    }
}
