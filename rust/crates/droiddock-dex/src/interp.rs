//! A deliberately small DEX interpreter: enough opcodes to run straight-line
//! methods, arithmetic, string constants, branches and static calls.
//!
//! This is the proof-of-concept core. It is not a compliant ART implementation:
//! there is no garbage collector, no class loading beyond the parsed file, no
//! exception handling, and object values are host strings rather than heap
//! objects.

use crate::dex::{Dex, EncodedMethod};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Uninit,
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Null,
    Obj(String),
}

impl Value {
    fn as_int(&self) -> Result<i32, String> {
        match self {
            Value::Int(v) => Ok(*v),
            Value::Uninit | Value::Null => Ok(0),
            other => Err(format!("expected int, found {other:?}")),
        }
    }
}

pub struct Vm<'a> {
    pub dex: &'a Dex<'a>,
    pub steps: std::cell::Cell<u64>,
}

const MAX_STEPS: u64 = 2_000_000;

impl<'a> Vm<'a> {
    pub fn new(dex: &'a Dex<'a>) -> Self {
        Vm {
            dex,
            steps: std::cell::Cell::new(0),
        }
    }

    fn find_method(&self, method_idx: u32) -> Option<EncodedMethod> {
        for cd in &self.dex.class_defs {
            for m in self.dex.class_methods(cd) {
                if m.method_idx == method_idx {
                    return Some(m);
                }
            }
        }
        None
    }

    pub fn invoke(&self, method_idx: u32, args: &[Value]) -> Result<Value, String> {
        let m = self
            .find_method(method_idx)
            .ok_or_else(|| format!("method idx {method_idx} not found in this dex"))?;
        let code = self
            .dex
            .code(m.code_off)
            .ok_or_else(|| "method has no code (abstract or native)".to_string())?;

        let mut regs = vec![Value::Uninit; code.registers_size as usize];
        let ins = code.ins_size as usize;
        let base = code.registers_size as usize - ins;
        for (i, a) in args.iter().take(ins).enumerate() {
            regs[base + i] = a.clone();
        }

        let insns = &code.insns;
        let mut pc: usize = 0;
        let mut last_result = Value::Uninit;

        loop {
            let n = self.steps.get() + 1;
            self.steps.set(n);
            if n > MAX_STEPS {
                return Err("step limit exceeded (runaway loop)".into());
            }
            if pc >= insns.len() {
                return Err("fell off the end of the method".into());
            }
            let unit = insns[pc];
            let op = (unit & 0xff) as u8;
            let a8 = (unit >> 8) as u8;
            let a4 = (unit >> 8) & 0x0f;
            let b4 = (unit >> 12) & 0x0f;

            match op {
                // nop
                0x00 => pc += 1,
                // move vA, vB  (12x)
                0x01 | 0x07 => {
                    regs[a4 as usize] = regs[b4 as usize].clone();
                    pc += 1;
                }
                // move/from16 vAA, vBBBB (22x)
                0x02 | 0x08 => {
                    let b = insns[pc + 1] as usize;
                    regs[a8 as usize] = regs[b].clone();
                    pc += 2;
                }
                // move-result / move-result-object (11x)
                0x0a | 0x0b => {
                    regs[a8 as usize] = last_result.clone();
                    pc += 1;
                }
                // return-void
                0x0e => return Ok(Value::Uninit),
                // return vAA / return-wide / return-object
                0x0f | 0x10 | 0x11 => return Ok(regs[a8 as usize].clone()),
                // const/4 vA, #+B (11n)
                0x12 => {
                    let mut b = b4 as i32;
                    if b > 7 {
                        b -= 16;
                    }
                    regs[a4 as usize] = Value::Int(b);
                    pc += 1;
                }
                // const/16 vAA, #+BBBB (21s)
                0x13 => {
                    regs[a8 as usize] = Value::Int(insns[pc + 1] as i16 as i32);
                    pc += 2;
                }
                // const vAA, #+BBBBBBBB (31i)
                0x14 => {
                    let v = ((insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16)) as i32;
                    regs[a8 as usize] = Value::Int(v);
                    pc += 3;
                }
                // const-string vAA, string@BBBB (21c)
                0x1a => {
                    let s = self.dex.string(insns[pc + 1] as u32);
                    regs[a8 as usize] = Value::Obj(s);
                    pc += 2;
                }
                // goto (10t) / goto/16 (20t) / goto/32 (30t)
                0x28 => {
                    let off = a8 as i8 as isize;
                    pc = (pc as isize + off) as usize;
                }
                0x29 => {
                    let off = insns[pc + 1] as i16 as isize;
                    pc = (pc as isize + off) as usize;
                }
                0x2a => {
                    let off = ((insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16)) as i32;
                    pc = (pc as isize + off as isize) as usize;
                }
                // if-eq .. if-le (22t)
                0x32..=0x37 => {
                    let a = regs[a4 as usize].as_int()?;
                    let b = regs[b4 as usize].as_int()?;
                    let off = insns[pc + 1] as i16 as isize;
                    let take = match op {
                        0x32 => a == b,
                        0x33 => a != b,
                        0x34 => a < b,
                        0x35 => a >= b,
                        0x36 => a > b,
                        _ => a <= b,
                    };
                    pc = if take { (pc as isize + off) as usize } else { pc + 2 };
                }
                // if-eqz .. if-lez (21t)
                0x38..=0x3d => {
                    let a = regs[a8 as usize].as_int()?;
                    let off = insns[pc + 1] as i16 as isize;
                    let take = match op {
                        0x38 => a == 0,
                        0x39 => a != 0,
                        0x3a => a < 0,
                        0x3b => a >= 0,
                        0x3c => a > 0,
                        _ => a <= 0,
                    };
                    pc = if take { (pc as isize + off) as usize } else { pc + 2 };
                }
                // invoke-static (35c)
                0x71 => {
                    let argc = a4 as usize;
                    let method_idx = insns[pc + 1] as u32;
                    let regs_word = insns[pc + 2];
                    let arg_regs = [
                        (regs_word & 0x0f) as usize,
                        ((regs_word >> 4) & 0x0f) as usize,
                        ((regs_word >> 8) & 0x0f) as usize,
                        ((regs_word >> 12) & 0x0f) as usize,
                    ];
                    let mut args = Vec::with_capacity(argc);
                    for r in arg_regs.iter().take(argc) {
                        args.push(regs[*r].clone());
                    }
                    let r = self.invoke(method_idx, &args)?;
                    last_result = r;
                    pc += 3;
                }
                // binop vAA, vBB, vCC (23x)
                0x90..=0xaf => {
                    let b = (insns[pc + 1] >> 8) as usize;
                    let c = (insns[pc + 1] & 0xff) as usize;
                    let x = regs[b].as_int()?;
                    let y = regs[c].as_int()?;
                    let v = match op {
                        0x90 => x.wrapping_add(y),
                        0x91 => x.wrapping_sub(y),
                        0x92 => x.wrapping_mul(y),
                        0x93 => {
                            if y == 0 {
                                return Err("divide by zero".into());
                            }
                            x.wrapping_div(y)
                        }
                        0x94 => {
                            if y == 0 {
                                return Err("remainder by zero".into());
                            }
                            x.wrapping_rem(y)
                        }
                        0x95 => x & y,
                        0x96 => x | y,
                        0x97 => x ^ y,
                        0x98 => x << (y & 31),
                        0x99 => x >> (y & 31),
                        0x9a => ((x as u32) >> (y & 31)) as i32,
                        other => return Err(format!("unimplemented binop {other:#04x}")),
                    };
                    regs[a8 as usize] = Value::Int(v);
                    pc += 2;
                }
                // binop/2addr vA, vB (12x)
                0xb0..=0xcf => {
                    let x = regs[a4 as usize].as_int()?;
                    let y = regs[b4 as usize].as_int()?;
                    let v = match op {
                        0xb0 => x.wrapping_add(y),
                        0xb1 => x.wrapping_sub(y),
                        0xb2 => x.wrapping_mul(y),
                        0xb3 => {
                            if y == 0 {
                                return Err("divide by zero".into());
                            }
                            x.wrapping_div(y)
                        }
                        0xb4 => {
                            if y == 0 {
                                return Err("remainder by zero".into());
                            }
                            x.wrapping_rem(y)
                        }
                        other => return Err(format!("unimplemented 2addr op {other:#04x}")),
                    };
                    regs[a4 as usize] = Value::Int(v);
                    pc += 1;
                }
                // binop/lit8 vAA, vBB, #+CC (22b)
                0xd8..=0xe2 => {
                    let b = (insns[pc + 1] & 0xff) as usize;
                    let lit = (insns[pc + 1] >> 8) as i8 as i32;
                    let x = regs[b].as_int()?;
                    let v = match op {
                        0xd8 => x.wrapping_add(lit),
                        0xd9 => x.wrapping_sub(lit),
                        0xda => x.wrapping_mul(lit),
                        other => return Err(format!("unimplemented lit8 op {other:#04x}")),
                    };
                    regs[a8 as usize] = Value::Int(v);
                    pc += 2;
                }
                other => {
                    return Err(format!("unimplemented opcode {other:#04x} at pc {pc}"));
                }
            }
        }
    }

    /// Resolve a method by class descriptor, name and shorty-ish signature.
    pub fn method_idx(&self, class: &str, name: &str, proto: &str) -> Option<u32> {
        for (i, _) in self.dex.method_ids.iter().enumerate() {
            let (c, n, p) = self.dex.method_name(i as u32);
            if c == class && n == name && p == proto {
                return Some(i as u32);
            }
        }
        None
    }
}
