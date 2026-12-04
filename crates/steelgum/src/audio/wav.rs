//! Reading the format and length of a WAV file without decoding its samples.

/// What a WAV file holds, read from its `fmt ` and `data` chunks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WavInfo {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub float: bool,
    /// The playing time of the sample data.
    pub seconds: f64,
}

const PCM: u16 = 1;
const IEEE_FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
const SAMPLE_RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;
const MAX_CHANNELS: u16 = 2;

/// Read a WAV file's format and length. The error says what is wrong in
/// words an author can act on. Steelgum plays mono or stereo integer PCM of
/// 8, 16, 24 or 32 bits, or 32-bit float, at 8 to 192 kHz.
pub fn inspect(bytes: &[u8]) -> Result<WavInfo, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file (no RIFF WAVE header)".into());
    }
    let mut rest = &bytes[12..];
    let mut format: Option<(u16, u16, u32, u32, u16, u16)> = None;
    while rest.len() >= 8 {
        let size = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let body = rest
            .get(8..8 + size)
            .ok_or("a WAV chunk runs past the end of the file")?;
        match &rest[..4] {
            b"fmt " => format = Some(read_format(body)?),
            b"data" => {
                let (tag, channels, sample_rate, byte_rate, block_align, bits) =
                    format.ok_or("the WAV data comes before its format chunk")?;
                return describe(tag, channels, sample_rate, byte_rate, block_align, bits).map(
                    |mut info| {
                        info.seconds = size as f64 / f64::from(byte_rate);
                        info
                    },
                );
            }
            _ => {}
        }
        // Chunks are padded to an even length; a missing pad byte ends the file.
        rest = rest.get(8 + size + size % 2..).unwrap_or(&[]);
    }
    Err("the WAV file has no data chunk".into())
}

fn read_format(body: &[u8]) -> Result<(u16, u16, u32, u32, u16, u16), String> {
    if body.len() < 16 {
        return Err("the WAV format chunk is too short".into());
    }
    let word = |at: usize| u16::from_le_bytes([body[at], body[at + 1]]);
    let long = |at: usize| u32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]);
    let mut tag = word(0);
    if tag == EXTENSIBLE {
        // The real format is the first two bytes of the sub-format GUID.
        if body.len() < 26 {
            return Err("the WAV extensible format chunk is too short".into());
        }
        tag = word(24);
    }
    Ok((tag, word(2), long(4), long(8), word(12), word(14)))
}

fn describe(
    tag: u16,
    channels: u16,
    sample_rate: u32,
    byte_rate: u32,
    block_align: u16,
    bits: u16,
) -> Result<WavInfo, String> {
    let float = match (tag, bits) {
        (PCM, 8 | 16 | 24 | 32) => false,
        (IEEE_FLOAT, 32) => true,
        (PCM | IEEE_FLOAT, _) => {
            return Err(format!("{bits}-bit samples are not supported"));
        }
        _ => {
            return Err(format!(
                "WAV format {tag} is compressed or unknown; use integer PCM or 32-bit float"
            ));
        }
    };
    if !(1..=MAX_CHANNELS).contains(&channels) {
        return Err(format!(
            "{channels} channels are not supported; use mono or stereo"
        ));
    }
    if !SAMPLE_RATES.contains(&sample_rate) {
        return Err(format!(
            "a sample rate of {sample_rate} Hz is not supported; use 8 to 192 kHz"
        ));
    }
    let frame = u32::from(channels) * u32::from(bits / 8);
    if u32::from(block_align) != frame || byte_rate != frame * sample_rate {
        return Err("the WAV format chunk's byte rate or block size is inconsistent".into());
    }
    Ok(WavInfo {
        channels,
        sample_rate,
        bits_per_sample: bits,
        float,
        seconds: 0.,
    })
}

/// A mono 16-bit PCM WAV file of a sine tone, for tests and fixtures.
pub fn tone(sample_rate: u32, seconds: f32, frequency: f32) -> Vec<u8> {
    let samples = (sample_rate as f32 * seconds).round() as u32;
    let data_bytes = samples * 2;
    let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&PCM.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    for index in 0..samples {
        let time = index as f32 / sample_rate as f32;
        // A short fade in and out keeps the tone from clicking.
        let fade = (time / 0.01).min((seconds - time) / 0.01).clamp(0., 1.);
        let value = (time * frequency * std::f32::consts::TAU).sin() * fade * 0.4;
        bytes.extend_from_slice(&((value * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_length_and_format_of_a_tone() {
        let info = inspect(&tone(22_050, 0.25, 440.)).expect("a valid WAV");
        assert_eq!(info.channels, 1);
        assert_eq!(info.sample_rate, 22_050);
        assert_eq!(info.bits_per_sample, 16);
        assert!((info.seconds - 0.25).abs() < 1e-3);
    }

    #[test]
    fn rejects_files_it_cannot_play() {
        assert!(inspect(b"OggS....").is_err_and(|error| error.contains("not a WAV")));
        let mut adpcm = tone(22_050, 0.1, 440.);
        adpcm[20] = 2;
        assert!(inspect(&adpcm).is_err_and(|error| error.contains("compressed")));
        let truncated = &tone(22_050, 0.1, 440.)[..30];
        assert!(inspect(truncated).is_err());
    }
}
