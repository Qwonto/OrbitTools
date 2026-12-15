//! Strict subset: classic single-disk ZIP, central-directory names only.
//! No seeking into compressed payloads, creating files, or following listed paths.
use super::{Result, MAX_BYTES, MAX_RECORD_BYTES};
use std::io::{Read, Seek, SeekFrom};

fn u16_at(data: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([data[i], data[i + 1]])
}
fn u32_at(data: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]])
}
fn chunk(input: &mut (impl Read + Seek), offset: u64, size: usize) -> Result<Vec<u8>> {
    input
        .seek(SeekFrom::Start(offset))
        .map_err(|_| "Could not seek in ZIP")?;
    let mut bytes = vec![0; size];
    input
        .read_exact(&mut bytes)
        .map_err(|_| "Truncated ZIP or read error")?;
    Ok(bytes)
}
fn check_extra(mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        if bytes.len() < 4 {
            return Err("Truncated ZIP extra record".into());
        }
        match u16_at(bytes, 0) {
            0x0001 => return Err("ZIP64 not supported".into()),
            0x7075 => {
                return Err("Alternate Unicode paths not supported; use a UTF-8 manifest".into())
            }
            _ => {}
        }
        let size = u16_at(bytes, 2) as usize;
        bytes = bytes.get(4 + size..).ok_or("Malformed ZIP extra record")?;
    }
    Ok(())
}
pub(super) fn names(mut input: impl Read + Seek) -> Result<Vec<String>> {
    let size = input
        .seek(SeekFrom::End(0))
        .map_err(|_| "Input is not seekable")?;
    if size < 22 {
        return Err("Not a complete ZIP".into());
    }
    let length = size.min(22 + u16::MAX as u64);
    let tail = chunk(&mut input, size - length, length as usize)?;
    let mut offsets = (0..=tail.len() - 22).filter(|i| {
        tail[*i..].starts_with(b"PK\x05\x06")
            && *i + 22 + u16_at(&tail, *i + 20) as usize == tail.len()
    });
    let last = offsets.next().ok_or("No valid end-of-directory record")?;
    if offsets.next().is_some() {
        return Err("Ambiguous ZIP directory".into());
    }
    let trailer = &tail[last..];
    let entries = u16_at(trailer, 10);
    if u32_at(trailer, 4) != 0 || u16_at(trailer, 8) != entries {
        return Err("Multi-volume ZIP not supported".into());
    }
    let dir_length = u32_at(trailer, 12);
    let start = u32_at(trailer, 16);
    if entries == u16::MAX || dir_length == u32::MAX || start == u32::MAX {
        return Err("ZIP64 or saturated ZIP metadata not supported".into());
    }
    if dir_length as usize > MAX_BYTES {
        return Err("ZIP directory exceeds 8 MiB".into());
    }
    if start as u64 + dir_length as u64 != size - length + last as u64 {
        return Err("Unrecognized ZIP layout or directory offset".into());
    }
    let central = chunk(&mut input, start as u64, dir_length as usize)?;
    let mut left = central.as_slice();
    let mut names = Vec::with_capacity(entries as usize);
    for _ in 0..entries {
        if left.len() < 46 || !left.starts_with(b"PK\x01\x02") {
            return Err("Invalid ZIP directory entry".into());
        }
        if u16_at(left, 34) != 0
            || u32_at(left, 20) == u32::MAX
            || u32_at(left, 24) == u32::MAX
            || u32_at(left, 42) >= start
        {
            return Err("Invalid, split or ZIP64 entry".into());
        }
        let flags = u16_at(left, 8);
        let n = u16_at(left, 28) as usize;
        let x = u16_at(left, 30) as usize;
        let comment = u16_at(left, 32) as usize;
        if n > MAX_RECORD_BYTES {
            return Err("A ZIP filename exceeds 32,768 bytes".into());
        }
        let record_size = 46 + n + x + comment;
        if record_size > left.len() {
            return Err("Truncated ZIP directory entry".into());
        }
        check_extra(&left[46 + n..46 + n + x])?;
        let name = &left[46..46 + n];
        if flags & 0x800 == 0 && !name.is_ascii() {
            return Err("Ambiguous ZIP encoding; supply a UTF-8 path list".into());
        }
        let name = std::str::from_utf8(name).map_err(|_| "ZIP filename is not UTF-8")?;
        names.push(name.to_string());
        left = &left[record_size..];
    }
    if !left.is_empty() {
        return Err("Unexpected data after ZIP entries".into());
    }
    Ok(names)
}
