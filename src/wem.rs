//! RIFF WEM inspection and header correction for the modern Wwise Vorbis layout.
use std::io::{self, Read, Result};
fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
fn slice(bytes: &[u8], at: usize, n: usize) -> Result<&[u8]> {
    bytes
        .get(at..at.checked_add(n).ok_or_else(|| bad("overflow"))?)
        .ok_or_else(|| bad("truncated WEM"))
}
fn u16_at(b: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(slice(b, i, 2)?.try_into().unwrap()))
}
fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(slice(b, i, 4)?.try_into().unwrap()))
}
#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Info {
    pub codec: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub channel_config: Option<u32>,
    pub samples: Option<u32>,
    pub duration_ms: Option<f64>,
    pub loop_points: Option<(u32, u32)>,
    pub first_packet: Option<u32>,
    pub packet_end: Option<u32>,
}
fn riff(b: &[u8]) -> Result<()> {
    if b.get(..4) != Some(b"RIFF") || b.get(8..12) != Some(b"WAVE") {
        return Err(bad("expected RIFF/WAVE"));
    }
    Ok(())
}
/// Reads only through the first audio packet header for the streaming replacement path.
pub fn inspect(mut r: impl Read) -> Result<Info> {
    let mut header = [0; 12];
    r.read_exact(&mut header)?;
    riff(&header)?;
    let mut fmt = None;
    let mut points = None;
    let mut pos = 12u64;
    let mut fact = None;
    loop {
        let mut h = [0; 8];
        r.read_exact(&mut h)?;
        let n = u32_at(&h, 4)? as u64;
        pos += 8;
        match &h[..4] {
            b"data" => {
                let f: Vec<u8> = fmt.ok_or_else(|| bad("missing fmt"))?;
                let codec = u16_at(&f, 0)?;
                let mut info = Info {
                    codec,
                    channels: u16_at(&f, 2)?,
                    sample_rate: u32_at(&f, 4)?,
                    channel_config: u32_at(&f, 20).ok(),
                    samples: fact,
                    duration_ms: None,
                    loop_points: points,
                    first_packet: None,
                    packet_end: None,
                };
                if codec == 0xffff && f.len() >= 66 {
                    info.samples = Some(u32_at(&f, 24)?);
                    let offset = u32_at(&f, 44)? as u64;
                    if offset + 2 > n {
                        return Err(bad("first packet outside data"));
                    }
                    skip(&mut r, offset)?;
                    let mut size = [0; 2];
                    r.read_exact(&mut size)?;
                    let end = offset + 2 + u16::from_le_bytes(size) as u64;
                    if end > n || pos + end > u32::MAX as u64 {
                        return Err(bad("invalid Vorbis packet size"));
                    }
                    info.first_packet = Some((pos + offset) as u32);
                    info.packet_end = Some((pos + end) as u32);
                }
                if codec == 0x3041 {
                    // Wwise Opus decodes at 48 kHz irrespective of the original source rate.
                    info.sample_rate = 48_000;
                    info.samples = Some(u32_at(&f, 0x18)?);
                }
                if info.sample_rate > 0 {
                    info.duration_ms = info
                        .samples
                        .map(|n| f64::from(n) * 1000.0 / f64::from(info.sample_rate));
                }
                return Ok(info);
            }
            b"fmt " | b"smpl" | b"fact" => {
                let mut bytes = vec![0; n.min(128) as usize];
                r.read_exact(&mut bytes)?;
                skip(&mut r, n - bytes.len() as u64)?;
                match &h[..4] {
                    b"fmt " => fmt = Some(bytes),
                    b"fact" => fact = Some(u32_at(&bytes, 0)?),
                    _ if u32_at(&bytes, 28)? > 0 => {
                        points = Some((
                            u32_at(&bytes, 44)?,
                            u32_at(&bytes, 48)?
                                .checked_add(1)
                                .ok_or_else(|| bad("invalid loop"))?,
                        ))
                    }
                    _ => {}
                }
            }
            _ => skip(&mut r, n)?,
        }
        skip(&mut r, n & 1)?;
        pos += n + (n & 1);
    }
}
fn skip(r: &mut impl Read, n: u64) -> Result<()> {
    if io::copy(&mut r.take(n), &mut io::sink())? != n {
        return Err(bad("truncated WEM chunk"));
    }
    Ok(())
}

/// Accumulate Vorbis overlap sizes. End is exclusive, as in the public loop API.
fn loop_fields(fmt: &mut [u8], data: &[u8], start: u32, end: u32) -> Result<()> {
    if start >= end || end > u32_at(fmt, 24)? {
        return Err(bad("invalid loop range"));
    }
    let setup = u32_at(fmt, 40)?;
    let mut p = u32_at(fmt, 44)? as usize;
    let mut prev = 0u64;
    let mut total = 0u64;
    let mut first = None;
    while p < data.len() {
        let n = u16_at(data, p)? as usize;
        let next = p + 2 + n;
        if n == 0 || next > data.len() {
            return Err(bad("invalid packet"));
        }
        let exponent = fmt[64 + (data[p + 2] & 1) as usize];
        if exponent > 16 {
            return Err(bad("invalid block exponent"));
        }
        let block = 1u64 << exponent;
        if prev != 0 {
            total += (prev + block) / 4
        }
        if total <= start as u64 {
            first = Some((p as u32, start - total as u32))
        }
        if total >= end as u64 {
            let (a, pre) = first.ok_or_else(|| bad("missing first packet"))?;
            let offset = |v: u32| {
                v.checked_sub(setup)
                    .ok_or_else(|| bad("invalid setup offset"))
            };
            fmt[28..32].copy_from_slice(&offset(a)?.to_le_bytes());
            fmt[32..36].copy_from_slice(&offset(next as u32)?.to_le_bytes());
            fmt[36..38].copy_from_slice(&(pre as u16).to_le_bytes());
            fmt[38..40].copy_from_slice(&((total - end as u64) as u16).to_le_bytes());
            return Ok(());
        }
        prev = block;
        p = next;
    }
    Err(bad("loop beyond audio packets"))
}
fn chunk(out: &mut Vec<u8>, name: &[u8], data: &[u8]) {
    out.extend(name);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0)
    }
}
pub fn fix(input: &[u8], points: Option<(u32, u32)>) -> Result<Vec<u8>> {
    riff(input)?;
    let mut chunks = vec![];
    let mut pos = 12;
    while pos < input.len() {
        let h = slice(input, pos, 8)?;
        let n = u32_at(h, 4)? as usize;
        chunks.push((&h[..4], slice(input, pos + 8, n)?));
        pos += 8 + n + (n & 1);
    }
    let data = chunks
        .iter()
        .find(|(tag, _)| *tag == b"data")
        .ok_or_else(|| bad("missing data"))?
        .1;
    let mut out = input[..12].to_vec();
    let mut found = false;
    for (tag, bytes) in chunks {
        match tag {
            b"fmt " => {
                if found || bytes.len() != 66 || u16_at(bytes, 0)? != 0xffff {
                    return Err(bad("expected modern Vorbis fmt"));
                }
                found = true;
                let mut fmt = bytes.to_vec();
                let (cfg, a, b): (u32, u32, u32) = match u16_at(bytes, 2)? {
                    1 => (0x4101, 18180, 18636),
                    2 => (0x3102, 16596, 17076),
                    _ => return Err(bad("expected mono or stereo")),
                };
                fmt[20..24].copy_from_slice(&cfg.to_le_bytes());
                fmt[52..56].copy_from_slice(&a.to_le_bytes());
                fmt[56..60].copy_from_slice(&b.to_le_bytes());
                if let Some((s, e)) = points {
                    loop_fields(&mut fmt, data, s, e)?;
                }
                chunk(&mut out, tag, &fmt);
            }
            b"smpl" if points.is_some() => continue,
            b"data" => {
                if let Some((s, e)) = points {
                    if s >= e {
                        return Err(bad("invalid loop range"));
                    }
                    let smpl: Vec<_> = [0, 0, 20833, 60, 0, 0, 0, 1, 0, 0, 0, s, e - 1, 0, 0]
                        .into_iter()
                        .flat_map(u32::to_le_bytes)
                        .collect();
                    chunk(&mut out, b"smpl", &smpl)
                }
                chunk(&mut out, tag, bytes)
            }
            _ => chunk(&mut out, tag, bytes),
        }
    }
    if !found {
        return Err(bad("missing fmt"));
    }
    let len = u32::try_from(out.len() - 8).map_err(|_| bad("RIFF too large"))?;
    out[4..8].copy_from_slice(&len.to_le_bytes());
    Ok(out)
}
