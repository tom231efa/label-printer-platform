//! Internal database envelope; never sent verbatim to a printer.
use crate::imaging::ColorCapability;
use anyhow::{Result, ensure};

pub const MIME: &str = "application/vnd.label-platform.png-pages";
pub const MAX_SOURCE_PAGES: usize = 100;
pub const MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_COLOR_SOURCE_BYTES: usize = 40 * 1024 * 1024;
pub const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_COLOR_PAGE_BYTES: usize = 16 * 1024 * 1024;
const MAGIC: &[u8; 8] = b"LPJP\x01\0\0\0";

/// Maximum single-page PNG size allowed for `capability`.
pub const fn max_page_bytes_for(capability: ColorCapability) -> usize {
    match capability {
        ColorCapability::Monochrome1Bit => MAX_PAGE_BYTES,
        ColorCapability::BiColorBlackRed | ColorCapability::FullColorRgb24 => MAX_COLOR_PAGE_BYTES,
    }
}

pub fn pack(pages: &[Vec<u8>]) -> Result<Vec<u8>> {
    pack_for_capability(pages, ColorCapability::Monochrome1Bit)
}

pub fn pack_for_capability(pages: &[Vec<u8>], capability: ColorCapability) -> Result<Vec<u8>> {
    let max_source = capability.max_source_bytes();
    let max_page = max_page_bytes_for(capability);
    ensure!(
        (1..=MAX_SOURCE_PAGES).contains(&pages.len()),
        "标签须在 1 到 100 张内"
    );
    let mut total = 0usize;
    for page in pages {
        ensure!(
            !page.is_empty() && page.len() <= max_page,
            if capability.is_monochrome() {
                "单张 PNG 须在 8 MB 以内"
            } else {
                "单张 PNG 须在 16 MB 以内"
            }
        );
        ensure!(page.starts_with(b"\x89PNG\r\n\x1a\n"), "仅支持 PNG 格式");
        total = total
            .checked_add(page.len())
            .filter(|n| *n <= max_source)
            .ok_or_else(|| {
                if capability.is_monochrome() {
                    anyhow::anyhow!("图像总大小超过 20 MB")
                } else {
                    anyhow::anyhow!("彩色图像总大小超过 40 MB")
                }
            })?;
    }
    let mut out = Vec::with_capacity(10 + pages.len() * 4 + total);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(pages.len() as u16).to_be_bytes());
    for page in pages {
        out.extend_from_slice(&(page.len() as u32).to_be_bytes());
        out.extend_from_slice(page);
    }
    Ok(out)
}

pub fn unpack(payload: &[u8]) -> Result<Vec<&[u8]>> {
    unpack_for_capability(payload, ColorCapability::Monochrome1Bit)
}

pub fn unpack_for_capability(payload: &[u8], capability: ColorCapability) -> Result<Vec<&[u8]>> {
    let max_source = capability.max_source_bytes();
    let max_page = max_page_bytes_for(capability);
    ensure!(
        payload.len() >= 10 && &payload[..8] == MAGIC,
        "任务图像数据无效"
    );
    ensure!(
        payload.len() <= max_source + 10 + 4 * MAX_SOURCE_PAGES,
        "任务图像数据超出限制"
    );
    let count = u16::from_be_bytes([payload[8], payload[9]]) as usize;
    ensure!((1..=MAX_SOURCE_PAGES).contains(&count), "任务图像数据无效");
    let mut pages = Vec::with_capacity(count);
    let mut cursor = 10usize;
    let mut total = 0usize;
    for _ in 0..count {
        let size = payload
            .get(cursor..cursor + 4)
            .ok_or_else(|| anyhow::anyhow!("任务图像数据无效"))?;
        let length = u32::from_be_bytes(size.try_into().expect("four-byte slice")) as usize;
        ensure!((1..=max_page).contains(&length), "任务图像数据无效");
        cursor += 4;
        let end = cursor
            .checked_add(length)
            .ok_or_else(|| anyhow::anyhow!("任务图像数据无效"))?;
        let page = payload
            .get(cursor..end)
            .ok_or_else(|| anyhow::anyhow!("任务图像数据无效"))?;
        ensure!(page.starts_with(b"\x89PNG\r\n\x1a\n"), "任务图像数据无效");
        total += length;
        ensure!(total <= max_source, "任务图像数据超出限制");
        pages.push(page);
        cursor = end;
    }
    ensure!(cursor == payload.len(), "任务图像数据无效");
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_envelope_preserves_exact_bytes_and_rejects_truncation_or_trailing_data() {
        let sources = vec![
            b"\x89PNG\r\n\x1a\nsource-one".to_vec(),
            b"\x89PNG\r\n\x1a\nsource-two".to_vec(),
        ];
        let payload = pack(&sources).unwrap();
        let pages = unpack(&payload).unwrap();
        assert_eq!(pages[0], sources[0]);
        assert_eq!(pages[1], sources[1]);
        assert!(pages[0].as_ptr() >= payload.as_ptr());
        for end in 0..payload.len() {
            assert!(unpack(&payload[..end]).is_err());
        }
        let mut trailing = payload.clone();
        trailing.push(0);
        assert!(unpack(&trailing).is_err());
        let mut wrong = payload;
        wrong[10..14].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(unpack(&wrong).is_err());
        assert!(pack(&[]).is_err());
        assert!(pack(&vec![sources[0].clone(); 101]).is_err());
    }
}
