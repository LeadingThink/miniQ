//! Bounded parsers for untrusted clipboard bytes. No OS handles are owned here.
fn u32_at(data: &[u8], offset: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(
        data.get(offset..offset + 4)
            .ok_or("剪贴板头部不完整")?
            .try_into()
            .map_err(|_| "剪贴板头部无效")?,
    ))
}

pub fn hdrop_wide(data: &[u8]) -> Result<Vec<String>, String> {
    if data.len() < 20 || u32_at(data, 16)? == 0 {
        return Err("需要 Unicode DROPFILES".into());
    }
    let offset = u32_at(data, 0)? as usize;
    if offset < 20 || offset % 2 != 0 || offset >= data.len() {
        return Err("DROPFILES 偏移无效".into());
    }
    let mut result = Vec::new();
    let mut item = Vec::new();
    for pair in data[offset..].chunks_exact(2) {
        let value = u16::from_le_bytes([pair[0], pair[1]]);
        if value == 0 {
            if item.is_empty() {
                return if result.is_empty() {
                    Err("文件列表为空".into())
                } else {
                    Ok(result)
                };
            }
            result.push(String::from_utf16(&item).map_err(|_| "文件路径 UTF-16 无效")?);
            item.clear();
        } else {
            item.push(value);
        }
    }
    Err("文件列表缺少双 NUL 终止符".into())
}

pub fn hdrop_bytes(paths: &[String]) -> Result<Vec<u8>, String> {
    if paths.is_empty() || paths.iter().any(|p| p.is_empty() || p.contains('\0')) {
        return Err("文件列表无效".into());
    }
    let mut data = vec![0; 20];
    data[..4].copy_from_slice(&20u32.to_le_bytes());
    data[16..20].copy_from_slice(&1u32.to_le_bytes());
    for path in paths {
        for unit in path.encode_utf16().chain(Some(0)) {
            data.extend(unit.to_le_bytes());
        }
    }
    data.extend([0, 0]);
    Ok(data)
}

/// Return pixel offset after validating dimensions, masks, palette and full storage.
pub fn dib_offset(data: &[u8]) -> Result<usize, String> {
    let header = u32_at(data, 0)? as usize;
    if !matches!(header, 40 | 108 | 124) || data.len() < header {
        return Err("不支持或不完整的 DIB 头".into());
    }
    let width = u32_at(data, 4)? as i32;
    let height = u32_at(data, 8)? as i32;
    let planes = u16::from_le_bytes(data[12..14].try_into().map_err(|_| "planes")?);
    let bits = u16::from_le_bytes(data[14..16].try_into().map_err(|_| "bits")?);
    let compression = u32_at(data, 16)?;
    if width <= 0
        || height == 0
        || height == i32::MIN
        || planes != 1
        || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32)
        || !(compression == 0 || compression == 3 && matches!(bits, 16 | 32))
    {
        return Err("DIB 尺寸、位深或压缩格式无效".into());
    }
    if header == 124 && (u32_at(data, 112)? != 0 || u32_at(data, 116)? != 0) {
        return Err("不支持带外部配置文件的 DIB".into());
    }
    let colors = u32_at(data, 32)? as usize;
    if bits <= 8 && colors > 1usize << bits {
        return Err("DIB 调色板无效".into());
    }
    let colors = if bits <= 8 && colors == 0 {
        1usize << bits
    } else {
        colors
    };
    let offset = header
        .checked_add(if header == 40 && compression == 3 {
            12
        } else {
            0
        })
        .and_then(|v| colors.checked_mul(4).and_then(|n| v.checked_add(n)))
        .ok_or("DIB 溢出")?;
    let stride = (width as u64 * bits as u64).div_ceil(32) * 4;
    let size = stride
        .checked_mul(height.unsigned_abs() as u64)
        .ok_or("DIB 溢出")?;
    if (offset as u64).checked_add(size).ok_or("DIB 溢出")? > data.len() as u64 {
        return Err("DIB 像素不完整".into());
    }
    Ok(offset)
}

pub fn dib_bmp(data: &[u8]) -> Result<Vec<u8>, String> {
    let offset = dib_offset(data)?;
    let len =
        u32::try_from(data.len().checked_add(14).ok_or("BMP 溢出")?).map_err(|_| "BMP 太大")?;
    let mut bmp = Vec::with_capacity(len as usize);
    bmp.extend(b"BM");
    bmp.extend(len.to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(((offset + 14) as u32).to_le_bytes());
    bmp.extend(data);
    Ok(bmp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_hdrop_multiple_chinese_long_paths_and_invalid_bounds() {
        let paths = vec![
            "C:\\中文\\图片.png".into(),
            format!("C:\\{}\\file.txt", "长".repeat(400)),
        ];
        let bytes = hdrop_bytes(&paths).unwrap();
        assert_eq!(hdrop_wide(&bytes).unwrap(), paths);
        for end in 0..bytes.len() - 2 {
            assert!(hdrop_wide(&bytes[..end]).is_err());
        }
        let mut bad = bytes.clone();
        bad[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(hdrop_wide(&bad).is_err());
    }
    #[test]
    fn attachment_dib_rejects_truncation_overflow_and_invalid_formats() {
        let mut dib = vec![0; 44];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        assert_eq!(dib_offset(&dib).unwrap(), 40);
        assert_eq!(&dib_bmp(&dib).unwrap()[..2], b"BM");
        let mut v5 = vec![0; 128];
        v5[..40].copy_from_slice(&dib[..40]);
        v5[..4].copy_from_slice(&124u32.to_le_bytes());
        assert_eq!(dib_offset(&v5).unwrap(), 124);
        v5[112..116].copy_from_slice(&1u32.to_le_bytes());
        assert!(dib_offset(&v5).is_err());
        for end in 0..44 {
            assert!(dib_offset(&dib[..end]).is_err());
        }
        dib[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(dib_offset(&dib).is_err());
    }
}
