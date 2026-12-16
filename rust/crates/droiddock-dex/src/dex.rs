//! Minimal DEX reader: enough to find a class, its methods, and their bytecode.
//!
//! Format reference: Android source `art/libdexfile/dex/dex_file.h` and
//! https://source.android.com/docs/core/runtime/dex-format
//!
//! Only little-endian, unoptimised DEX files are handled, which is what d8 emits.

pub struct Dex<'a> {
    pub data: &'a [u8],
    pub string_ids: Vec<u32>,
    pub type_ids: Vec<u32>,
    pub proto_ids: Vec<(u32, u32, u32)>,
    pub method_ids: Vec<(u16, u16, u32)>,
    pub class_defs: Vec<ClassDef>,
}

#[derive(Clone, Copy)]
pub struct ClassDef {
    pub class_idx: u32,
    pub superclass_idx: u32,
    pub class_data_off: u32,
}

#[derive(Clone, Copy)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub code_off: u32,
}

#[derive(Clone)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub insns: Vec<u16>,
}

fn rd_u16(d: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([d[off], d[off + 1]])
}

fn rd_u32(d: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]])
}

pub fn uleb128(d: &[u8], mut off: usize) -> (u32, usize) {
    let mut result: u32 = 0;
    let mut shift = 0;
    loop {
        let b = d[off];
        off += 1;
        result |= ((b & 0x7f) as u32) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift > 28 {
            break;
        }
    }
    (result, off)
}

impl<'a> Dex<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Dex<'a>, String> {
        if data.len() < 0x70 {
            return Err("file shorter than a DEX header".into());
        }
        if &data[0..4] != b"dex\n" {
            return Err(format!("bad magic: {:?}", &data[0..8]));
        }
        let endian = rd_u32(data, 0x28);
        if endian != 0x1234_5678 {
            return Err(format!("unsupported endian tag {endian:#x}"));
        }
        let file_size = rd_u32(data, 0x20) as usize;
        if file_size > data.len() {
            return Err(format!(
                "header claims {file_size} bytes, only {} present",
                data.len()
            ));
        }

        let mut string_ids = Vec::new();
        let (n, off) = (rd_u32(data, 0x38) as usize, rd_u32(data, 0x3c) as usize);
        for i in 0..n {
            string_ids.push(rd_u32(data, off + i * 4));
        }

        let mut type_ids = Vec::new();
        let (n, off) = (rd_u32(data, 0x40) as usize, rd_u32(data, 0x44) as usize);
        for i in 0..n {
            type_ids.push(rd_u32(data, off + i * 4));
        }

        let mut proto_ids = Vec::new();
        let (n, off) = (rd_u32(data, 0x48) as usize, rd_u32(data, 0x4c) as usize);
        for i in 0..n {
            let base = off + i * 12;
            proto_ids.push((
                rd_u32(data, base),
                rd_u32(data, base + 4),
                rd_u32(data, base + 8),
            ));
        }

        let mut method_ids = Vec::new();
        let (n, off) = (rd_u32(data, 0x58) as usize, rd_u32(data, 0x5c) as usize);
        for i in 0..n {
            let base = off + i * 8;
            method_ids.push((
                rd_u16(data, base),
                rd_u16(data, base + 2),
                rd_u32(data, base + 4),
            ));
        }

        let mut class_defs = Vec::new();
        let (n, off) = (rd_u32(data, 0x60) as usize, rd_u32(data, 0x64) as usize);
        for i in 0..n {
            let base = off + i * 32;
            class_defs.push(ClassDef {
                class_idx: rd_u32(data, base),
                superclass_idx: rd_u32(data, base + 8),
                class_data_off: rd_u32(data, base + 24),
            });
        }

        Ok(Dex {
            data,
            string_ids,
            type_ids,
            proto_ids,
            method_ids,
            class_defs,
        })
    }

    pub fn string(&self, idx: u32) -> String {
        let off = self.string_ids[idx as usize] as usize;
        let (_, mut p) = uleb128(self.data, off);
        let mut out = String::new();
        loop {
            let b = self.data[p];
            if b == 0 {
                break;
            }
            if b < 0x80 {
                out.push(b as char);
                p += 1;
            } else if b & 0xe0 == 0xc0 {
                let b2 = self.data[p + 1];
                let cp = (((b & 0x1f) as u32) << 6) | (b2 & 0x3f) as u32;
                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                p += 2;
            } else if b & 0xf0 == 0xe0 {
                let b2 = self.data[p + 1];
                let b3 = self.data[p + 2];
                let cp = (((b & 0x0f) as u32) << 12)
                    | (((b2 & 0x3f) as u32) << 6)
                    | (b3 & 0x3f) as u32;
                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                p += 3;
            } else {
                let b2 = self.data[p + 1];
                let b3 = self.data[p + 2];
                let b4 = self.data[p + 3];
                let cp = (((b & 0x07) as u32) << 18)
                    | (((b2 & 0x3f) as u32) << 12)
                    | (((b3 & 0x3f) as u32) << 6)
                    | (b4 & 0x3f) as u32;
                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                p += 4;
            }
        }
        out
    }

    pub fn type_name(&self, type_idx: u32) -> String {
        let sidx = self.type_ids[type_idx as usize];
        self.string(sidx)
    }

    pub fn method_name(&self, method_idx: u32) -> (String, String, String) {
        let (class_idx, proto_idx, name_idx) = self.method_ids[method_idx as usize];
        let class = self.type_name(class_idx as u32);
        let name = self.string(name_idx);
        let (_, ret, params_off) = self.proto_ids[proto_idx as usize];
        let ret_s = self.type_name(ret);
        let mut params = Vec::new();
        if params_off != 0 {
            let mut p = params_off as usize;
            let n = rd_u32(self.data, p) as usize;
            p += 4;
            for _ in 0..n {
                let t = rd_u16(self.data, p);
                p += 2;
                params.push(self.type_name(t as u32));
            }
        }
        (class, name, format!("({}){}", params.join(""), ret_s))
    }

    pub fn find_class(&self, descriptor: &str) -> Option<&ClassDef> {
        self.class_defs
            .iter()
            .find(|cd| self.type_name(cd.class_idx) == descriptor)
    }

    /// Direct and virtual methods of a class, in DEX order.
    pub fn class_methods(&self, cd: &ClassDef) -> Vec<EncodedMethod> {
        let mut out = Vec::new();
        if cd.class_data_off == 0 {
            return out;
        }
        let mut p = cd.class_data_off as usize;
        let (static_fields, p2) = uleb128(self.data, p);
        p = p2;
        let (instance_fields, p2) = uleb128(self.data, p);
        p = p2;
        let (direct_methods, p2) = uleb128(self.data, p);
        p = p2;
        let (virtual_methods, p2) = uleb128(self.data, p);
        p = p2;
        for _ in 0..(static_fields + instance_fields) {
            let (_, p2) = uleb128(self.data, p);
            p = p2;
            let (_, p2) = uleb128(self.data, p);
            p = p2;
        }
        for count in [direct_methods, virtual_methods] {
            let mut idx: u32 = 0;
            for _ in 0..count {
                let (diff, p2) = uleb128(self.data, p);
                p = p2;
                idx = idx.wrapping_add(diff);
                let (flags, p2) = uleb128(self.data, p);
                p = p2;
                let (code_off, p2) = uleb128(self.data, p);
                p = p2;
                out.push(EncodedMethod {
                    method_idx: idx,
                    access_flags: flags,
                    code_off,
                });
            }
        }
        out
    }

    pub fn code(&self, off: u32) -> Option<CodeItem> {
        if off == 0 {
            return None;
        }
        let base = off as usize;
        let registers_size = rd_u16(self.data, base);
        let ins_size = rd_u16(self.data, base + 2);
        let outs_size = rd_u16(self.data, base + 4);
        let insns_size = rd_u32(self.data, base + 12) as usize;
        let mut insns = Vec::with_capacity(insns_size);
        let p = base + 16;
        for i in 0..insns_size {
            insns.push(rd_u16(self.data, p + i * 2));
        }
        Some(CodeItem {
            registers_size,
            ins_size,
            outs_size,
            insns,
        })
    }
}
