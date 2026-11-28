pub mod antidec;
pub mod gm80;
pub mod gm81;

use crate::{GameVersion, reader::ReaderError, upx};
use std::io::{self, Seek, SeekFrom};

/// How [`find`] unlocked a file: where its game data starts and which protections it took off.
///
/// The reader records this and the writer reverses exactly it, so a file cannot be read by one
/// detection and written by another that disagrees with it.
#[derive(Copy, Clone)]
pub enum Layout {
    /// Plain 8.0: the data sits in the clear from `start`.
    Gm80 { start: usize },
    /// Plain 8.1: GameMaker's own xor layer, which also says where the data starts.
    Gm81 { header: gm81::Header },
    /// antidec2 over the whole tail of the file, from the data header on; an 8.1 game carries 8.1's
    /// xor layer underneath it. `upx` says the runner in front is packed, so its code is not editable.
    Antidec { start: usize, settings: antidec::Metadata, gm81: Option<gm81::Header>, upx: bool },
}

impl Layout {
    /// First byte of the game data: where a patcher starts writing.
    pub fn start(&self) -> usize {
        match self {
            Layout::Gm80 { start } | Layout::Antidec { start, .. } => *start,
            Layout::Gm81 { header } => header.data_start as usize,
        }
    }

    pub fn version(&self) -> GameVersion {
        match self {
            Layout::Gm80 { .. } | Layout::Antidec { gm81: None, .. } => GameVersion::GameMaker8_0,
            Layout::Gm81 { .. } | Layout::Antidec { gm81: Some(_), .. } => GameVersion::GameMaker8_1,
        }
    }
}

/// Identifies the game version and start of gamedata header, given a data cursor.
/// Also removes any version-specific encryptions, and leaves the cursor at the start of the data.
pub fn find<F>(
    exe: &mut io::Cursor<&mut [u8]>,
    logger: Option<F>,
    upx_data: Option<(u32, u32)>,
) -> Result<Layout, ReaderError>
where
    F: Copy + Fn(&str),
{
    // The antidec2 loading sequence lives in the runner's code, which UPX packs; the data it
    // decrypts is outside the packed sections either way, so it is decrypted in `exe` itself.
    let mut unpacked = match upx_data {
        Some((max_size, disk_offset)) => {
            let unpacked = upx::unpack(exe, max_size, disk_offset, logger)?;
            log!(logger, "Successfully unpacked UPX - output is {} bytes", unpacked.len());
            Some(unpacked)
        },
        None => None,
    };
    let antidec = {
        let mut runner = match unpacked.as_deref_mut() {
            Some(unpacked) => io::Cursor::new(unpacked),
            None => io::Cursor::new(&mut **exe.get_mut()),
        };
        match antidec::check80(&mut runner)? {
            Some(settings) => Some((settings, false)),
            None => antidec::check81(&mut runner)?.map(|settings| (settings, true)),
        }
    };

    match antidec {
        Some((settings, is81)) => {
            log!(
                logger,
                "Found GM8.{} antidec2 loading sequence, decrypting with exe_load_offset:0x{:X} header_start:0x{:X} \
                 xor_mask:0x{:X} add_mask:0x{:X} sub_mask:0x{:X}",
                if is81 { 1 } else { 0 },
                settings.exe_load_offset,
                settings.header_start,
                settings.xor_mask,
                settings.add_mask,
                settings.sub_mask
            );
            if !antidec::decrypt(exe, settings)? {
                // Antidec couldn't be decrypted with the settings we read, so we must have got the format wrong
                return Err(ReaderError::UnknownFormat)
            }
            let gm81 = if is81 {
                if gm81::seek_value(exe, 0xF7140067)?.is_none() {
                    log!(logger, "Didn't find GM81 magic value (0xF7140067) before EOF, so giving up");
                    return Err(ReaderError::UnknownFormat)
                }
                let header = gm81::decrypt(exe, logger, gm81::XorMethod::Normal)?;
                exe.seek(SeekFrom::Current(20))?;
                Some(header)
            } else {
                // 8.0-specific header, but no point strict-checking it because antidec puts random garbage there.
                exe.seek(SeekFrom::Current(16))?;
                None
            };
            Ok(Layout::Antidec { start: exe.position() as usize, settings, gm81, upx: upx_data.is_some() })
        },
        None if upx_data.is_some() => Err(ReaderError::UnknownFormat),
        None => {
            if gm80::check(exe, logger)? {
                Ok(Layout::Gm80 { start: exe.position() as usize })
            } else if let Some(header) = gm81::find(exe.get_ref(), logger).or_else(|| gm81::find_lazy(exe.get_ref())) {
                log!(logger, "Decrypting GM8.1 protection (seed1: {}, seed2: {})", header.seed1, header.seed2);
                gm81::apply(exe.get_mut(), &header);
                exe.set_position(header.data_start);
                Ok(Layout::Gm81 { header })
            } else {
                Err(ReaderError::UnknownFormat)
            }
        },
    }
}
