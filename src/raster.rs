/// Загрузка и подготовка растровых изображений для слоёв сцены.
///
/// Декодирование выполняется через `image`; результат — RGBA8-пиксели,
/// готовые для загрузки в текстуру GPU. Никаких GPU-ресурсов здесь нет:
/// модуль только читает файлы и преобразует пиксели.
use std::fmt;
use std::path::{Path, PathBuf};

/// Изображение, декодированное в память: пиксели RGBA8 построчно сверху вниз.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl DecodedImage {
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.rgba.is_empty()
    }
}

/// Ошибка загрузки растрового слоя: файл отсутствует/не читается или
/// содержимое не является поддерживаемым изображением.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RasterError {
    Io { path: PathBuf, details: String },
    Decode { path: PathBuf, details: String },
}

impl fmt::Display for RasterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, details } => {
                write!(f, "Не удалось прочитать файл {}: {details}", path.display())
            }
            Self::Decode { path, details } => {
                write!(f, "Файл {} не является поддерживаемым изображением PNG/JPG: {details}", path.display())
            }
        }
    }
}

impl std::error::Error for RasterError {}

/// Декодирует PNG/JPG в RGBA8-пиксели. Отсутствующий, пустой или
/// повреждённый файл даёт ошибку без паники.
pub fn load_raster(path: &Path) -> Result<DecodedImage, RasterError> {
    let decode = |error: image::ImageError| match error {
        image::ImageError::IoError(error) => RasterError::Io {
            path: path.to_path_buf(),
            details: error.to_string(),
        },
        other => RasterError::Decode {
            path: path.to_path_buf(),
            details: other.to_string(),
        },
    };
    let image = image::open(path).map_err(decode)?.to_rgba8();
    let (width, height) = image.dimensions();
    Ok(DecodedImage { width, height, rgba: image.into_raw() })
}

/// Приводит размер изображения к лимиту текстуры GPU: если обе стороны
/// умещаются — возвращает исходный размер, иначе масштабирует пропорционально
/// так, чтобы большая сторона равнялась `limit`.
pub fn fit_within(width: u32, height: u32, limit: u32) -> (u32, u32) {
    let limit = limit.max(1);
    let max_side = width.max(height);
    if max_side <= limit {
        return (width.max(1), height.max(1));
    }
    let scale = limit as f64 / max_side as f64;
    let fit = |side: u32| ((side as f64) * scale).round().max(1.0) as u32;
    (fit(width), fit(height))
}

/// Уменьшает изображение до размеров, умещающихся в `limit` (см. [`fit_within`]).
pub fn fit_image(image: &DecodedImage, limit: u32) -> DecodedImage {
    let (width, height) = fit_within(image.width, image.height, limit);
    if (width, height) == (image.width, image.height) {
        return image.clone();
    }
    let rgba = image::RgbaImage::from_raw(image.width, image.height, image.rgba.clone())
        .expect("RGBA8-буфер всегда кратен четырём байтам на пиксель");
    let resized = image::imageops::resize(
        &rgba,
        width,
        height,
        image::imageops::FilterType::Triangle,
    );
    DecodedImage { width, height, rgba: resized.into_raw() }
}

/// Текстура-плейсхолдер для слоя, чей файл изображения отсутствует или не
/// читается: контрастная шахматная заливка, чтобы на сцене было видно, где
/// находится слой с потерянной картинкой, а индексы GPU-слоёв не сдвигались.
pub fn missing_placeholder_image() -> DecodedImage {
    const SIZE: u32 = 64;
    const CELL: u32 = 8;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dark = (x / CELL + y / CELL).is_multiple_of(2);
            let color: [u8; 4] = if dark {
                [225, 70, 110, 255]
            } else {
                [50, 50, 60, 255]
            };
            rgba.extend_from_slice(&color);
        }
    }
    DecodedImage { width: SIZE, height: SIZE, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("mamay-fpv-test-{}-{name}", std::process::id()))
    }

    /// Сохраняет PNG заданного размера (красный градиент) и возвращает путь;
    /// файл удаляется в конце теста.
    fn save_test_png(path: &Path, width: u32, height: u32) {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[x as u8, y as u8, 128, 255]);
            }
        }
        let image = image::RgbaImage::from_raw(width, height, rgba).expect("тестовые пиксели валидны");
        image.save(path).expect("записать тестовый PNG");
    }

    #[test]
    fn load_raster_decodes_png_to_rgba() {
        let path = temp_path("ok.png");
        save_test_png(&path, 4, 3);
        let decoded = load_raster(&path).expect("PNG должен декодироваться");
        std::fs::remove_file(&path).ok();
        assert_eq!((decoded.width, decoded.height), (4, 3));
        assert_eq!(decoded.rgba.len(), 4 * 3 * 4);
        // Первый пиксель (0,0) — начало градиента, альфа всегда непрозрачна.
        assert_eq!(&decoded.rgba[0..4], &[0, 0, 128, 255]);
        assert!(!decoded.is_empty());
    }

    #[test]
    fn load_raster_reports_missing_file() {
        let missing = temp_path("missing.png");
        let error = load_raster(&missing).expect_err("файла нет");
        assert!(matches!(error, RasterError::Io { .. }), "неожиданная ошибка: {error}");
        assert!(error.to_string().contains("Не удалось прочитать"));
    }

    #[test]
    fn load_raster_reports_corrupt_file() {
        let path = temp_path("corrupt.png");
        std::fs::write(&path, b"this is not an image").expect("записать битый файл");
        let error = load_raster(&path).expect_err("битый файл не должен декодироваться");
        std::fs::remove_file(&path).ok();
        assert!(matches!(error, RasterError::Decode { .. }), "неожиданная ошибка: {error}");
        assert!(error.to_string().contains("не является поддерживаемым изображением"));
    }

    #[test]
    fn fit_within_keeps_small_images_unchanged() {
        assert_eq!(fit_within(800, 600, 8192), (800, 600));
        assert_eq!(fit_within(8192, 8192, 8192), (8192, 8192));
        // Вырожденные размеры не допускаются: минимум 1 пиксель.
        assert_eq!(fit_within(0, 0, 8192), (1, 1));
    }

    #[test]
    fn fit_within_scales_down_preserving_aspect() {
        assert_eq!(fit_within(16_384, 8192, 8192), (8192, 4096));
        assert_eq!(fit_within(8192, 16_384, 8192), (4096, 8192));
        let (w, h) = fit_within(10_000, 5000, 8192);
        assert!(w <= 8192 && h <= 8192);
        assert!((w as f64 / h as f64 - 2.0).abs() < 0.01, "пропорция потеряна: {w}×{h}");
    }

    #[test]
    fn missing_placeholder_has_valid_size_and_opaque_checkerboard() {
        let image = missing_placeholder_image();
        assert_eq!((image.width, image.height), (64, 64));
        assert_eq!(image.rgba.len(), 64 * 64 * 4);
        assert_ne!(&image.rgba[0..4], &image.rgba[(8 * 64) * 4..(8 * 64 + 1) * 4]);
        assert!(image.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
    }

    #[test]
    fn fit_image_resizes_only_when_needed() {
        let image = DecodedImage { width: 8, height: 4, rgba: vec![255; 8 * 4 * 4] };
        let same = fit_image(&image, 8192);
        assert_eq!(same, image);
        let big = DecodedImage { width: 16_000, height: 8000, rgba: vec![128; 16_000 * 8000 * 4] };
        let fitted = fit_image(&big, 4096);
        assert_eq!((fitted.width, fitted.height), (4096, 2048));
        assert_eq!(fitted.rgba.len(), 4096 * 2048 * 4);
    }
}
