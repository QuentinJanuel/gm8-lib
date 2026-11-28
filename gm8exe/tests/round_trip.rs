//! Read, change, write, read again, for every layout the reader accepts: plain 8.0, plain 8.1
//! (found by its loading sequence or by its default header), and antidec2 over 8.0 or 8.1, with and
//! without UPX packing the runner. The runners are synthetic -- zeros, with the bytes each check
//! reads put where it reads them, ported from Fruit Pie's format-detector fixtures.
//!
//! This proves the writer reverses what the reader did. It does not prove the real runner agrees;
//! only running a patched game does.

use gm8exe::{
    asset::{Constant, PascalString},
    gamedata::{antidec, gm81, Layout},
    reader, writer,
};

fn put(exe: &mut [u8], at: usize, bytes: &[u8]) {
    exe[at..at + bytes.len()].copy_from_slice(bytes);
}

fn put_u32(exe: &mut [u8], at: usize, value: u32) {
    put(exe, at, &value.to_le_bytes());
}

/// A PE header for `read_pe_header`, with the given (name, virtual size, disk address) sections.
fn pe(size: usize, sections: &[(&[u8; 4], u32, u32)]) -> Vec<u8> {
    let mut exe = vec![0u8; size];
    put(&mut exe, 0, b"MZ");
    put_u32(&mut exe, 0x3C, 0x80);
    put(&mut exe, 0x80, b"PE\0\0\x4C\x01");
    put(&mut exe, 0x86, &(sections.len() as u16).to_le_bytes());
    put(&mut exe, 0x94, &0xE0u16.to_le_bytes());
    for (i, (name, virtual_size, disk_address)) in sections.iter().enumerate() {
        let at = 0x80 + 24 + 0xE0 + i * 40;
        put(&mut exe, at, &name[..]);
        put_u32(&mut exe, at + 8, *virtual_size);
        put_u32(&mut exe, at + 16, *virtual_size);
        put_u32(&mut exe, at + 20, *disk_address);
    }
    exe
}

/// The smallest game the reader accepts: every setting off, no DLL, no assets.
fn game_data() -> Vec<u8> {
    let mut data = Vec::new();
    writer::write_compressed_block(&mut data, &[0u8; 4 * 40]).unwrap();
    data.extend_from_slice(&[0u8; 8]); // DLL name "", DLL length 0
    // Garbage count to included files: counts and section versions, all zero.
    let mut body = vec![0u8; 4 * 36];
    writer::write_compressed_block(&mut body, &[0u8; 4 * 12]).unwrap(); // help dialog
    body.extend_from_slice(&[0u8; 16]); // library init strings, room order
    writer::write_encrypted_gamedata(&mut data, &body, &writer::default_swap_table()).unwrap();
    data
}

const GM81_MAGIC: u32 = 0xF7140067;
const DATA_CHECK: [u8; 14] = [0x8B, 0x45, 0xFC, 0xE8, 0xEE, 0xFD, 0xFF, 0xFF, 0x3B, 0x45, 0xF8, 0x74, 0x05, 0xE8];

/// 8.1's header: the magic split across two dwords by byte, the hash key number, a seed, 20 bytes.
/// Returns the xor layer it describes, with the game data written after it in the clear.
fn put_gm81_header(exe: &mut Vec<u8>, at: usize) -> gm81::Header {
    let m = GM81_MAGIC.to_le_bytes();
    exe.resize(exe.len().max(at + 16), 0);
    put(exe, at, &[0, m[1], 0, m[3], m[0], 0, m[2], 0]);
    put_u32(exe, at + 8, 1234);
    put_u32(exe, at + 12, 0x5EED);
    let header = gm81::header_at(exe, at as u64, gm81::XorMethod::Normal).unwrap();
    exe.resize(header.data_start as usize, 0);
    exe.extend_from_slice(&game_data());
    header
}

fn plain80() -> Vec<u8> {
    let mut exe = pe(0x150000, &[]);
    put(&mut exe, 0xA49BE, &[0x8B, 0x45, 0xF4, 0xE8, 0x2A, 0xBD, 0xFD, 0xFF, 0x3D]);
    put_u32(&mut exe, 0xA49C7, 0xF47);
    put(&mut exe, 0xA49CB, &[0x0F, 0x85, 0x18, 0x01, 0x00, 0x00]);
    put_u32(&mut exe, 0x144AC0, 0x14C000);
    put_u32(&mut exe, 0x14C000, 0xF47);
    put_u32(&mut exe, 0x14C004, 0x320);
    exe.truncate(0x14C010);
    exe.extend_from_slice(&game_data());
    exe
}

fn plain81(lazy: bool) -> Vec<u8> {
    let mut exe = pe(0x400000, &[]);
    exe[0x10BD49] = 0x74; // the data check's JZ
    let header_at = if lazy {
        3800004
    } else {
        put(&mut exe, 0x226CF3, &[0xE8, 0x80, 0xF2, 0xDD, 0xFF, 0xC7, 0x45, 0xF0]);
        put_u32(&mut exe, 0x226CFB, 0x300000);
        put(&mut exe, 0x226D7C, &[0x81, 0x7D, 0xEC]);
        put_u32(&mut exe, 0x226D7F, GM81_MAGIC);
        exe[0x226D83] = 0x74;
        0x300000
    };
    let header = put_gm81_header(&mut exe, header_at);
    gm81::apply(&mut exe, &header);
    exe
}

/// antidec2's loading sequence for 8.0 or 8.1, its masks stored xor'd with one byte, as it ships.
fn put_antidec(runner: &mut [u8], is81: bool, settings: antidec::Metadata) {
    let mask = 0x5Au8;
    let dword = u32::from_ne_bytes([mask; 4]);
    let (load, header, xor, add, sub) = if is81 {
        put(runner, 0x462CC, &[0x80, 0x34, 0x08, mask, 0xE2, 0xFA, 0xE9]);
        (0x46255, 0x1F0C53, 0x46283, 0x46274, 0x46293)
    } else {
        runner[0x32336] = mask;
        put(runner, 0x32337, &[0xE2, 0xF7, 0xC7, 0x05, 0x2E, 0x2F, 0x43, 0x00]);
        (0x322A9, 0x144AC0, 0x322D3, 0x322D8, 0x322E4)
    };
    put_u32(runner, load, settings.exe_load_offset ^ dword);
    put_u32(runner, header, settings.header_start);
    put_u32(runner, xor, settings.xor_mask ^ dword);
    put_u32(runner, add, settings.add_mask ^ dword);
    put_u32(runner, sub, settings.sub_mask ^ dword);
}

/// UPX's bitstream as `upx::unpack` reads it: instruction bits 32 to a little-endian dword, most
/// significant first, with the bytes read between two dwords' bits stored after the first.
#[derive(Default)]
struct Upx {
    out: Vec<u8>,
    word: u32,
    bits: u32,
    pending: Vec<u8>,
}

impl Upx {
    fn bit(&mut self, bit: bool) {
        if self.bits == 32 {
            self.flush();
        }
        self.word = (self.word << 1) | bit as u32;
        self.bits += 1;
    }

    fn flush(&mut self) {
        self.out.extend_from_slice(&self.word.to_le_bytes());
        self.out.append(&mut self.pending);
        self.word = 0;
        self.bits = 0;
    }

    /// Literals only, then the one exit: a length value of 0x1000002 and the byte 0xFF.
    fn pack(image: &[u8]) -> Vec<u8> {
        let mut upx = Upx::default();
        for &byte in &image[0x400..] {
            upx.bit(true);
            upx.pending.push(byte);
        }
        upx.bit(false);
        for bit in uvar6_bits(0x1000002) {
            upx.bit(bit);
        }
        upx.pending.push(0xFF);
        while upx.bits < 32 {
            upx.word <<= 1;
            upx.bits += 1;
        }
        upx.flush();
        upx.out
    }
}

/// The bits that drive the unpacker's length accumulator from 1 to `target`, found by search.
fn uvar6_bits(target: u32) -> Vec<bool> {
    fn go(value: u32, target: u32, bits: &mut Vec<bool>) -> bool {
        for b in [false, true] {
            let shifted = (value << 1) | b as u32;
            if shifted == target {
                bits.extend([b, true]);
                return true
            }
            for c in [false, true] {
                let next = ((shifted - 1) << 1) | c as u32;
                if next > target || next < 1 {
                    continue
                }
                bits.extend([b, false, c]);
                if go(next, target, bits) {
                    return true
                }
                bits.truncate(bits.len() - 3);
            }
        }
        false
    }
    let mut bits = Vec::new();
    assert!(go(1, target, &mut bits));
    bits
}

fn antidec(is81: bool, upx: bool) -> Vec<u8> {
    let settings = antidec::Metadata {
        exe_load_offset: if upx { 0x400000 } else { 0x200000 },
        header_start: 0x1000,
        xor_mask: 0x12345678,
        add_mask: 0x9ABCDEF0,
        sub_mask: 0x0F0F0F0F,
    };
    let mut runner = vec![0u8; 0x1F1000];
    put_antidec(&mut runner, is81, settings);
    if is81 {
        put(&mut runner, 0x100000, &DATA_CHECK);
    }
    let mut exe = if upx {
        let stream = Upx::pack(&runner);
        let mut exe = pe(0x1000 + 0xD + stream.len(), &[
            (b"UPX0", runner.len() as u32, 0),
            (b"UPX1", stream.len() as u32, 0x1000),
        ]);
        put(&mut exe, 0x100D, &stream);
        exe
    } else {
        let mut exe = pe(runner.len(), &[]);
        exe[0x400..].copy_from_slice(&runner[0x400..]);
        exe
    };
    let offset = (settings.exe_load_offset + settings.header_start) as usize;
    exe.resize(offset, 0);
    let header = if is81 { Some(put_gm81_header(&mut exe, offset)) } else { None };
    if header.is_none() {
        exe.extend_from_slice(&[0u8; 16]);
        exe.extend_from_slice(&game_data());
    }
    exe.resize(exe.len().next_multiple_of(4), 0);
    if let Some(header) = header {
        gm81::apply(&mut exe, &header);
    }
    antidec::encrypt(&mut exe, settings);
    exe
}

fn kind(layout: &Layout) -> &'static str {
    match layout {
        Layout::Gm80 { .. } => "8.0",
        Layout::Gm81 { .. } => "8.1",
        Layout::Antidec { gm81: None, upx: false, .. } => "antidec 8.0",
        Layout::Antidec { gm81: None, upx: true, .. } => "UPX antidec 8.0",
        Layout::Antidec { gm81: Some(_), upx: false, .. } => "antidec 8.1",
        Layout::Antidec { gm81: Some(_), upx: true, .. } => "UPX antidec 8.1",
    }
}

/// Patches `original` through the reader and writer, then checks the change reads back.
fn round_trip(original: Vec<u8>, expect: &str) -> Result<Vec<u8>, std::io::Error> {
    let mut exe = original.clone();
    let mut assets = reader::from_exe(&mut exe, None::<fn(&str)>, false, false).expect("read");
    assert_eq!(kind(&assets.layout), expect);
    assets.game_id = 0xC0FFEE;
    assets.constants.push(Constant { name: PascalString::from("patched"), expression: PascalString::from("1") });
    let written = writer::to_exe(&assets, &exe)?;

    let mut again = written.clone();
    let reread = reader::from_exe(&mut again, None::<fn(&str)>, false, false).expect("read the patched game");
    assert_eq!(kind(&reread.layout), expect);
    assert_eq!(reread.game_id, 0xC0FFEE);
    assert_eq!(reread.constants.len(), 1);
    // The runner itself, packed or not, is carried byte for byte, bar the data check's JZ made a JMP.
    let runner_end = match assets.layout {
        Layout::Antidec { settings, .. } => settings.exe_load_offset as usize,
        layout => layout.start(),
    };
    let changed = (0..runner_end).filter(|&i| written[i] != original[i]);
    assert!(changed.clone().all(|i| original[i] == 0x74 && written[i] == 0xEB), "{expect}: the runner changed");
    assert!(changed.count() <= 1);
    Ok(written)
}

#[test]
fn plain_80() {
    round_trip(plain80(), "8.0").unwrap();
}

#[test]
fn plain_81_by_loading_sequence_and_by_default_header() {
    for lazy in [false, true] {
        let written = round_trip(plain81(lazy), "8.1").unwrap();
        assert_eq!(written[0x10BD49], 0xEB, "the data check is disarmed");
    }
}

#[test]
fn antidec_80_with_and_without_upx() {
    round_trip(antidec(false, false), "antidec 8.0").unwrap();
    round_trip(antidec(false, true), "UPX antidec 8.0").unwrap();
}

#[test]
fn antidec_81_disarms_its_data_check() {
    let written = round_trip(antidec(true, false), "antidec 8.1").unwrap();
    assert_eq!(written[0x100000 + 11], 0xEB);
}

/// The check sits in packed code there, so the writer refuses rather than ship a game that quits.
#[test]
fn upx_antidec_81_is_refused_clearly() {
    let err = round_trip(antidec(true, true), "UPX antidec 8.1").unwrap_err();
    assert!(err.to_string().contains("UPX-packed"), "{err}");
}
