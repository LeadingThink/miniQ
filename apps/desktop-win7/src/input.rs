#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{click_left, move_cursor, screenshot_to_file, type_text};

#[cfg(not(windows))]
pub fn screenshot_to_file(_path: &std::path::Path) -> Result<(), String> { Err("GDI 截图只支持 Windows".into()) }

#[cfg(not(windows))]
pub fn move_cursor(_x: i32, _y: i32) -> Result<(), String> { Err("Win32 输入只支持 Windows".into()) }

#[cfg(not(windows))]
pub fn click_left() -> Result<(), String> { Err("Win32 输入只支持 Windows".into()) }

#[cfg(not(windows))]
pub fn type_text(_text: &str) -> Result<(), String> { Err("Win32 输入只支持 Windows".into()) }

#[cfg(any(windows, test))]
const BMP_HEADER_SIZE: usize = 54;

#[cfg(any(windows, test))]
#[derive(Debug)]
struct BmpLayout {
	pixel_bytes: usize,
	file_bytes: u32,
}

#[cfg(any(windows, test))]
impl BmpLayout {
	fn new(width: i32, height: i32) -> Result<Self, String> {
		if width <= 0 || height <= 0 {
			return Err("截图宽高必须为正数".into());
		}
		// 32-bit BI_RGB rows are already DWORD-aligned.
		let pixel_bytes = (width as u64).checked_mul(4)
			.and_then(|stride| stride.checked_mul(height as u64))
			.ok_or("截图像素大小溢出")?;
		let file_bytes = pixel_bytes.checked_add(BMP_HEADER_SIZE as u64)
			.and_then(|size| u32::try_from(size).ok())
			.ok_or("BMP 文件大小超出 u32 范围")?;
		let pixel_bytes = usize::try_from(pixel_bytes).map_err(|_| "截图超出地址空间")?;
		if pixel_bytes > isize::MAX as usize {
			return Err("截图超出可分配大小".into());
		}
		Ok(Self { pixel_bytes, file_bytes })
	}

	fn header(&self, width: i32, height: i32) -> [u8; BMP_HEADER_SIZE] {
		let mut bytes = [0; BMP_HEADER_SIZE];
		bytes[..2].copy_from_slice(b"BM");
		bytes[2..6].copy_from_slice(&self.file_bytes.to_le_bytes());
		bytes[10..14].copy_from_slice(&(BMP_HEADER_SIZE as u32).to_le_bytes());
		bytes[14..18].copy_from_slice(&40u32.to_le_bytes());
		bytes[18..22].copy_from_slice(&width.to_le_bytes());
		// Negative height stores rows top-down, matching the GetDIBits request.
		bytes[22..26].copy_from_slice(&(-height).to_le_bytes());
		bytes[26..28].copy_from_slice(&1u16.to_le_bytes());
		bytes[28..30].copy_from_slice(&32u16.to_le_bytes());
		bytes[34..38].copy_from_slice(&(self.pixel_bytes as u32).to_le_bytes());
		bytes
	}
}

#[cfg(any(windows, test))]
fn absolute_coordinate(value: i32, origin: i32, extent: i32) -> Result<i32, String> {
	let offset = i64::from(value) - i64::from(origin);
	if extent <= 0 || offset < 0 || offset >= i64::from(extent) {
		return Err("鼠标坐标不在虚拟屏幕范围内".into());
	}
	// SendInput maps [0, 65535] onto the desktop. Aim at the pixel centre.
	Ok((((offset * 2 + 1) * 65536) / (i64::from(extent) * 2)).min(65535) as i32)
}

#[cfg(any(windows, test))]
fn unicode_batches(text: &str, mut emit: impl FnMut(&[u16]) -> Result<(), String>) -> Result<(), String> {
	// Keep surrogate pairs together, without allocating proportional to the text.
	let mut batch = [0u16; 128];
	let mut used = 0;
	for character in text.chars() {
		let mut units = [0u16; 2];
		let units = character.encode_utf16(&mut units);
		if used + units.len() > batch.len() {
			emit(&batch[..used])?;
			used = 0;
		}
		batch[used..used + units.len()].copy_from_slice(units);
		used += units.len();
	}
	if used != 0 { emit(&batch[..used])?; }
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn bmp_header_is_little_endian_top_down_and_32_bit() {
		let layout = BmpLayout::new(3, 2).unwrap();
		assert_eq!(layout.pixel_bytes, 24);
		assert_eq!(layout.file_bytes, 78);
		let header = layout.header(3, 2);
		assert_eq!(&header[..2], b"BM");
		assert_eq!(&header[2..6], &78u32.to_le_bytes());
		assert_eq!(&header[10..14], &54u32.to_le_bytes());
		assert_eq!(&header[14..18], &40u32.to_le_bytes());
		assert_eq!(&header[18..22], &3i32.to_le_bytes());
		assert_eq!(&header[22..26], &(-2i32).to_le_bytes());
		assert_eq!(&header[26..30], &[1, 0, 32, 0]);
		assert_eq!(&header[30..34], &[0; 4]);
		assert_eq!(&header[34..38], &24u32.to_le_bytes());
		assert_eq!(&header[38..], &[0; 16]);
	}

	#[test]
	fn bmp_rejects_invalid_dimensions_and_oversized_files() {
		for (width, height) in [(0, 1), (1, 0), (-1, 1), (1, i32::MIN),
			(i32::MAX, i32::MAX), (i32::MAX, 1), (32768, 32768)] {
			assert!(BmpLayout::new(width, height).is_err());
		}
	}

	#[test]
	fn coordinates_handle_negative_origins_edges_and_single_pixel() {
		assert_eq!(absolute_coordinate(-1920, -1920, 3840).unwrap(), 8);
		assert_eq!(absolute_coordinate(1919, -1920, 3840).unwrap(), 65527);
		assert_eq!(absolute_coordinate(-1, -1, 1).unwrap(), 32768);
		assert!(absolute_coordinate(i32::MAX, i32::MIN, i32::MAX).is_err());
		assert!(absolute_coordinate(-1921, -1920, 3840).is_err());
		assert!(absolute_coordinate(1920, -1920, 3840).is_err());
		assert!(absolute_coordinate(0, 0, 0).is_err());
		assert!(absolute_coordinate(0, 0, -1).is_err());
	}

	#[test]
	fn unicode_batches_preserve_all_units_and_surrogate_pairs() {
		let text = format!("{}😀中文\0{}", "a".repeat(127), "𠮷".repeat(150));
		let mut actual = Vec::new();
		unicode_batches(&text, |batch| {
			assert!(batch.len() <= 128);
			assert!(String::from_utf16(batch).is_ok());
			actual.extend_from_slice(batch);
			Ok(())
		}).unwrap();
		assert_eq!(actual, text.encode_utf16().collect::<Vec<_>>());
	}

	#[test]
	fn unicode_empty_is_noop_and_failure_stops_batches() {
		unicode_batches("", |_| panic!("empty input must not emit")).unwrap();
		let mut calls = 0;
		let result = unicode_batches(&"a".repeat(300), |_| {
			calls += 1;
			Err("injection failed".into())
		});
		assert_eq!(result.unwrap_err(), "injection failed");
		assert_eq!(calls, 1);
	}
}