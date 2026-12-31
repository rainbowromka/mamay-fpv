//! Сохранение и загрузка документа сцены в версионируемом JSON-файле.
//!
//! Модуль работает только с данными `SceneDocument` и файловой системой
//! (чтение/запись JSON), без GPU и окон. Пути к изображениям записываются
//! относительно папки файла сцены (если изображение на другом диске — как есть).
//! Проверка доступности самих картинок при загрузке не выполняется: это делает
//! движок при построении GPU-слоёв, поэтому слои с пропавшими файлами и их
//! параметры не теряются.

use std::fmt;
use std::path::{Component, Path, PathBuf};

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::baseline::Baseline;
use crate::scene::{RasterLayer, Rect, SceneDocument};
use crate::structural_lines::StructuralLine;

pub const SCENE_FORMAT_VERSION: u32 = 1;
pub const SCENE_FILE_EXTENSION: &str = "json";

#[derive(Debug)]
pub enum SceneIoError {
    Io(String),
    Format(String),
    UnsupportedVersion(u64),
    InvalidData(String),
}

impl fmt::Display for SceneIoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(details) => write!(f, "{details}"),
            Self::Format(details) => {
                write!(f, "не удалось разобрать файл сцены: {details}")
            }
            Self::UnsupportedVersion(version) => write!(
                f,
                "версия файла сцены {version} не поддерживается (поддерживается версия {SCENE_FORMAT_VERSION})"
            ),
            Self::InvalidData(details) => {
                write!(f, "некорректные данные в файле сцены: {details}")
            }
        }
    }
}

impl std::error::Error for SceneIoError {}

#[derive(Debug, Serialize, Deserialize)]
struct SceneFile {
    version: u32,
    half_extent: f32,
    show_surface: bool,
    show_grid: bool,
    show_rasters: bool,
    raster_opacity_enabled: bool,
    #[serde(default = "default_true")]
    show_structural_lines: bool,
    #[serde(default)]
    structural_lines: Vec<StructuralLineFile>,
    layers: Vec<LayerFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StructuralLineFile {
    points: Vec<[f32; 2]>,
    color: [f32; 3],
}

#[derive(Debug, Serialize, Deserialize)]
struct LayerFile {
    name: String,
    path: String,
    bounds: BoundsFile,
    opacity: f32,
    visible: bool,
    rotation: f32,
    baseline: Option<BaselineFile>,
    #[serde(default = "default_true")]
    baseline_scale: bool,
    #[serde(default = "default_true")]
    baseline_rotate: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
struct BoundsFile {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

#[derive(Debug, Serialize, Deserialize)]
struct BaselineFile {
    a: [f32; 2],
    b: [f32; 2],
}

/// Добавляет расширение `.json`, если пользователь не указал расширение явно.
pub fn with_json_extension(mut path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension(SCENE_FILE_EXTENSION);
    }
    path
}

/// Сохраняет документ в JSON с относительными путями картинок от папки `path`.
pub fn save_scene(path: &Path, scene: &SceneDocument) -> Result<(), SceneIoError> {
    let scene_dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file = SceneFile {
        version: SCENE_FORMAT_VERSION,
        half_extent: scene.half_extent,
        show_surface: scene.show_surface,
        show_grid: scene.show_grid,
        show_rasters: scene.show_rasters,
        raster_opacity_enabled: scene.raster_opacity_enabled,
        show_structural_lines: scene.show_structural_lines,
        structural_lines: scene
            .structural_lines
            .iter()
            .map(|line| StructuralLineFile {
                points: line.points.iter().map(|p| [p.x, p.y]).collect(),
                color: [line.color.x, line.color.y, line.color.z],
            })
            .collect(),
        layers: scene
            .raster_layers
            .iter()
            .map(|layer| LayerFile {
                name: layer.name.clone(),
                path: relative_image_path(scene_dir, &layer.path)
                    .to_string_lossy()
                    .replace('\\', "/"),
                bounds: BoundsFile {
                    min_x: layer.bounds.min_x,
                    min_y: layer.bounds.min_y,
                    max_x: layer.bounds.max_x,
                    max_y: layer.bounds.max_y,
                },
                opacity: layer.opacity,
                visible: layer.visible,
                rotation: layer.rotation,
                baseline: layer.baseline.map(|b| BaselineFile {
                    a: [b.a.x, b.a.y],
                    b: [b.b.x, b.b.y],
                }),
                baseline_scale: layer.baseline_scale,
                baseline_rotate: layer.baseline_rotate,
            })
            .collect(),
    };
    let json = serde_json::to_string_pretty(&file)
        .map_err(|error| SceneIoError::Format(format!("сериализация JSON: {error}")))?;
    std::fs::write(path, json).map_err(|error| {
        SceneIoError::Io(format!(
            "не удалось записать файл сцены {}: {error}",
            path.display()
        ))
    })
}

/// Читает JSON документа сцены и разрешает относительные пути картинок от
/// папки файла. Режимы привязки и группового сдвига после загрузки выключены.
pub fn load_scene(path: &Path) -> Result<SceneDocument, SceneIoError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        SceneIoError::Io(format!(
            "не удалось прочитать файл сцены {}: {error}",
            path.display()
        ))
    })?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| SceneIoError::Format(error.to_string()))?;
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            SceneIoError::Format("в корне документа нет целочисленного поля version".to_owned())
        })?;
    if version != u64::from(SCENE_FORMAT_VERSION) {
        return Err(SceneIoError::UnsupportedVersion(version));
    }
    let file: SceneFile = serde_json::from_value(value)
        .map_err(|error| SceneIoError::Format(error.to_string()))?;
    if !file.half_extent.is_finite() || file.half_extent <= 0.0 {
        return Err(SceneIoError::InvalidData(
            "размер половины сцены half_extent должен быть положительным конечным числом".into(),
        ));
    }

    let scene_dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut raster_layers = Vec::with_capacity(file.layers.len());
    for layer in file.layers {
        let b = &layer.bounds;
        if ![b.min_x, b.min_y, b.max_x, b.max_y].iter().all(|v| v.is_finite())
            || b.max_x <= b.min_x
            || b.max_y <= b.min_y
        {
            return Err(SceneIoError::InvalidData(format!(
                "слой «{}» имеет некорректные границы",
                layer.name
            )));
        }
        if !layer.opacity.is_finite() || !layer.rotation.is_finite() {
            return Err(SceneIoError::InvalidData(format!(
                "слой «{}» имеет некорректную прозрачность или поворот",
                layer.name
            )));
        }
        let baseline = match layer.baseline {
            Some(line) => {
                if !line.a.iter().chain(line.b.iter()).all(|v| v.is_finite()) {
                    return Err(SceneIoError::InvalidData(format!(
                        "базисная линия слоя «{}» содержит неконечные координаты",
                        layer.name
                    )));
                }
                Some(Baseline {
                    a: Vec2::new(line.a[0], line.a[1]),
                    b: Vec2::new(line.b[0], line.b[1]),
                })
            }
            None => None,
        };
        raster_layers.push(RasterLayer {
            name: layer.name,
            path: resolve_image_path(scene_dir, &PathBuf::from(layer.path)),
            bounds: Rect {
                min_x: b.min_x,
                min_y: b.min_y,
                max_x: b.max_x,
                max_y: b.max_y,
            },
            opacity: layer.opacity.clamp(0.0, 1.0),
            visible: layer.visible,
            rotation: layer.rotation,
            baseline,
            baseline_scale: layer.baseline_scale,
            baseline_rotate: layer.baseline_rotate,
            image_missing: false,
        });
    }

    let structural_lines = parse_structural_lines(file.structural_lines)?;

    Ok(SceneDocument {
        half_extent: file.half_extent,
        show_surface: file.show_surface,
        show_wireframe: false,
        surface_above_rasters: false,
        surface_opacity: 1.0,
        surface_grid_step: crate::terrain::DEFAULT_SURFACE_GRID_STEP,
        terrain: None,
        embedded_line_indices: Vec::new(),
        show_grid: file.show_grid,
        show_rasters: file.show_rasters,
        raster_opacity_enabled: file.raster_opacity_enabled,
        baseline_mode_enabled: false,
        group_move_enabled: false,
        show_structural_lines: file.show_structural_lines,
        raster_layers,
        structural_lines,
    })
}

/// Проверяет и собирает структурные линии из записей JSON: не меньше 2 конечных
/// точек на линию и конечный цвет RGB в `0..=1`. При нарушении возвращает
/// `InvalidData`, не создавая частичный список.
fn parse_structural_lines(files: Vec<StructuralLineFile>) -> Result<Vec<StructuralLine>, SceneIoError> {
    let mut lines = Vec::with_capacity(files.len());
    for (index, file) in files.into_iter().enumerate() {
        if file.points.len() < 2 {
            return Err(SceneIoError::InvalidData(format!(
                "структурная линия {} должна содержать не меньше 2 точек (сейчас {})",
                index + 1,
                file.points.len()
            )));
        }
        if !file.points.iter().flatten().all(|v| v.is_finite()) {
            return Err(SceneIoError::InvalidData(format!(
                "структурная линия {} содержит неконечные координаты точек",
                index + 1
            )));
        }
        if !file.color.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)) {
            return Err(SceneIoError::InvalidData(format!(
                "структурная линия {} имеет цвет вне диапазона 0..=1",
                index + 1
            )));
        }
        lines.push(StructuralLine {
            points: file.points.into_iter().map(|[x, y]| Vec2::new(x, y)).collect(),
            color: Vec3::new(file.color[0], file.color[1], file.color[2]),
        });
    }
    Ok(lines)
}

/// Относительный путь от `base_dir` к `target` в стиле `../images/a.png`.
/// Лексический расчёт без обращения к диску: отсутствующие файлы тоже работают.
/// Если `target` относительный или префиксы/корни различаются (разные диски
/// Windows) — возвращает исходный путь без изменений.
pub fn relative_image_path(base_dir: &Path, target: &Path) -> PathBuf {
    if !target.is_absolute() {
        return target.to_path_buf();
    }
    let base_abs = std::path::absolute(base_dir).unwrap_or_else(|_| base_dir.to_path_buf());
    let base_components: Vec<Component<'_>> = base_abs.components().collect();
    let target_components: Vec<Component<'_>> = target.components().collect();
    if base_components.first() != target_components.first() {
        return target.to_path_buf();
    }
    // Префикс диска и корень должны совпадать, иначе относительный путь невозможен.
    let common = base_components
        .iter()
        .zip(target_components.iter())
        .take_while(|(a, b)| a == b)
        .count();
    if common == 0 || !matches!(target_components[common - 1], Component::Normal(_)) {
        return target.to_path_buf();
    }
    let mut rel = PathBuf::new();
    for component in &base_components[common..] {
        if matches!(component, Component::Normal(_)) {
            rel.push("..");
        }
    }
    for component in &target_components[common..] {
        rel.push(component.as_os_str());
    }
    if rel.as_os_str().is_empty() {
        rel.push(".");
    }
    rel
}

/// Разрешает сохранённый путь картинки относительно папки сцены и лексически
/// нормализует `.` и `..` (без обращения к файловой системе).
pub fn resolve_image_path(scene_dir: &Path, stored: &Path) -> PathBuf {
    if stored.is_absolute() {
        return clean_path(stored);
    }
    clean_path(&scene_dir.join(stored))
}

fn clean_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let can_pop = result
                    .components()
                    .next_back()
                    .is_some_and(|last| matches!(last, Component::Normal(_)));
                if can_pop {
                    result.pop();
                } else if !result.has_root() {
                    result.push("..");
                }
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "mamay-scene-io-{}-{tag}-{n}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("создать временную папку");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn sample_scene() -> SceneDocument {
        let mut scene = SceneDocument::new();
        scene.show_surface = false;
        scene.show_grid = false;
        scene.show_rasters = true;
        scene.raster_opacity_enabled = true;
        scene.baseline_mode_enabled = true;
        scene.group_move_enabled = true;

        let mut first = RasterLayer::new(
            "первый".into(),
            PathBuf::from("images/a.png"),
            800,
            400,
        );
        first.bounds = Rect {
            min_x: -120.5,
            min_y: 40.25,
            max_x: 480.0,
            max_y: 340.0,
        };
        first.opacity = 0.35;
        first.visible = false;
        first.rotation = 0.7;
        first.baseline = Some(Baseline {
            a: Vec2::new(-0.5, -0.25),
            b: Vec2::new(0.5, 0.25),
        });
        first.baseline_scale = false;
        first.baseline_rotate = true;
        scene.add_raster_layer(first);

        let mut second = RasterLayer::new(
            "второй".into(),
            PathBuf::from("other/b.jpg"),
            300,
            600,
        );
        second.translate(500.0, -200.0);
        second.set_half_size(Vec2::new(120.0, 80.0));
        second.rotation = -1.2;
        second.baseline_scale = false;
        scene.add_raster_layer(second);
        scene
    }

    fn rooted(rel: &str) -> PathBuf {
        let rel = rel.trim_start_matches('/');
        #[cfg(windows)]
        {
            PathBuf::from("C:/").join(rel)
        }
        #[cfg(not(windows))]
        {
            Path::new("/").join(rel)
        }
    }

    #[test]
    fn relative_path_walks_subdirs_and_siblings() {
        let base = rooted("work/scenes");
        assert_eq!(
            relative_image_path(&base, &rooted("work/scenes/img/a.png")),
            PathBuf::from("img/a.png")
        );
        assert_eq!(
            relative_image_path(&base, &rooted("work/assets/b.jpg")),
            PathBuf::from("../assets/b.jpg")
        );
        assert_eq!(
            relative_image_path(&rooted("work/scenes/sub"), &rooted("work/scenes/a.png")),
            PathBuf::from("../a.png")
        );
        // Относительный путь возвращается как есть.
        assert_eq!(
            relative_image_path(&base, Path::new("rel/a.png")),
            PathBuf::from("rel/a.png")
        );
    }

    #[test]
    fn resolve_normalizes_dots_and_handles_missing_files() {
        assert_eq!(
            resolve_image_path(&rooted("work/scenes"), Path::new("../img/./a.png")),
            rooted("work/img/a.png")
        );
        assert_eq!(
            resolve_image_path(&rooted("work/scenes"), &rooted("abs/x.png")),
            rooted("abs/x.png")
        );
    }

    #[cfg(windows)]
    #[test]
    fn different_drive_falls_back_to_absolute_path() {
        let base = Path::new(r"D:\scenes");
        let other = Path::new(r"E:\images\a.png");
        assert_eq!(relative_image_path(base, other), other.to_path_buf());
    }

    #[test]
    fn save_and_load_roundtrip_preserves_layers_order_and_baselines() {
        let dir = TempDir::new("roundtrip");
        let sub = dir.0.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(dir.0.join("images")).unwrap();

        // В реальном пути первый слой лежит рядом с файлом сцены, второй — в подпапке.
        let image_abs = dir.0.join("images").join("a.png");
        let mut scene = sample_scene();
        scene.raster_layers[0].path = image_abs.clone();
        scene.raster_layers[1].path = sub.join("b.jpg");

        let scene_path = sub.join("map.json");
        save_scene(&scene_path, &scene).expect("сцена сохраняется");

        let text = std::fs::read_to_string(&scene_path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["version"], serde_json::json!(SCENE_FORMAT_VERSION));
        assert_eq!(value["layers"][0]["path"], serde_json::json!("../images/a.png"));
        assert_eq!(value["layers"][1]["path"], serde_json::json!("b.jpg"));

        let loaded = load_scene(&scene_path).expect("сцена загружается");
        assert_eq!(loaded.half_extent, scene.half_extent);
        assert_eq!(loaded.show_surface, scene.show_surface);
        assert_eq!(loaded.show_grid, scene.show_grid);
        assert_eq!(loaded.show_rasters, scene.show_rasters);
        assert_eq!(loaded.raster_opacity_enabled, scene.raster_opacity_enabled);
        assert!(!loaded.baseline_mode_enabled, "сессионные режимы после загрузки выключены");
        assert!(!loaded.group_move_enabled);
        assert_eq!(loaded.raster_layers.len(), 2);
        assert_eq!(loaded.raster_layers[0], scene.raster_layers[0]);
        assert_eq!(loaded.raster_layers[1], scene.raster_layers[1]);
    }

    #[test]
    fn missing_images_still_load_as_layers_with_original_resolved_paths() {
        let dir = TempDir::new("missing");
        let mut scene = sample_scene();
        scene.raster_layers[0].path = dir.0.join("absent").join("no1.png");
        scene.raster_layers[1].path = dir.0.join("no2.png");
        let scene_path = dir.0.join("scene.json");
        save_scene(&scene_path, &scene).unwrap();

        let loaded = load_scene(&scene_path).expect("отсутствие картинок не мешает открытию сцены");
        assert_eq!(loaded.raster_layers.len(), 2);
        assert_eq!(loaded.raster_layers[0].path, scene.raster_layers[0].path);
        assert_eq!(loaded.raster_layers[1].path, scene.raster_layers[1].path);
        assert!(loaded.raster_layers.iter().all(|l| !l.image_missing));
        assert_eq!(loaded.raster_layers[0].baseline, scene.raster_layers[0].baseline);
    }

    #[test]
    fn rejects_unsupported_version_and_broken_json_without_panic() {
        let dir = TempDir::new("invalid");
        let scene_path = dir.0.join("scene.json");

        std::fs::write(&scene_path, b"{ not json").unwrap();
        assert!(matches!(load_scene(&scene_path), Err(SceneIoError::Format(_))));

        std::fs::write(&scene_path, br#"{"version": 99}"#).unwrap();
        assert!(matches!(
            load_scene(&scene_path),
            Err(SceneIoError::UnsupportedVersion(99))
        ));

        let mut scene = sample_scene();
        save_scene(&scene_path, &scene).unwrap();
        let mut value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&scene_path).unwrap()).unwrap();
        value["layers"][0]["bounds"]["max_x"] = serde_json::json!(-9999.0);
        std::fs::write(&scene_path, serde_json::to_string(&value).unwrap()).unwrap();
        assert!(matches!(
            load_scene(&scene_path),
            Err(SceneIoError::InvalidData(_))
        ));

        scene.raster_layers.clear();
        save_scene(&scene_path, &scene).unwrap();
        let loaded = load_scene(&scene_path).expect("пустая сцена тоже валидна");
        assert!(loaded.raster_layers.is_empty());
    }

    #[test]
    fn structural_lines_roundtrip_and_flag_preserved() {
        let dir = TempDir::new("sl-roundtrip");
        let path = dir.0.join("scene.json");
        for flag in [true, false] {
            let mut scene = sample_scene();
            scene.show_structural_lines = flag;
            scene.structural_lines = vec![
                StructuralLine {
                    points: vec![Vec2::new(-1234.5, 678.25), Vec2::new(0.0, -42.0), Vec2::new(1999.0, 100.0)],
                    color: Vec3::new(0.0, 0.898_039_2, 0.690_196_1),
                },
                StructuralLine {
                    points: vec![Vec2::new(10.0, 20.0), Vec2::new(30.0, 40.0)],
                    color: Vec3::new(1.0, 0.5, 0.0),
                },
            ];
            save_scene(&path, &scene).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(value["version"], serde_json::json!(1));
            assert_eq!(value["show_structural_lines"], serde_json::json!(flag));
            assert_eq!(value["structural_lines"][0]["points"][1], serde_json::json!([0.0, -42.0]));
            let loaded = load_scene(&path).unwrap();
            assert_eq!(loaded.show_structural_lines, flag);
            assert_eq!(loaded.structural_lines, scene.structural_lines);
        }
    }

    #[test]
    fn old_v1_json_without_structural_fields_loads_with_defaults() {
        let dir = TempDir::new("sl-old-json");
        let path = dir.0.join("scene.json");
        let mut scene = sample_scene();
        scene.structural_lines.push(StructuralLine {
            points: vec![Vec2::ZERO, Vec2::ONE],
            color: Vec3::ONE,
        });
        scene.show_structural_lines = false;
        save_scene(&path, &scene).unwrap();

        let mut value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.remove("structural_lines");
        obj.remove("show_structural_lines");
        std::fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();

        let loaded = load_scene(&path).expect("старый JSON v1 открывается без ошибок");
        assert!(loaded.structural_lines.is_empty());
        assert!(loaded.show_structural_lines, "по умолчанию галочка включена");
    }

    #[test]
    fn invalid_structural_lines_rejected_with_invalid_data() {
        let dir = TempDir::new("sl-invalid");
        let path = dir.0.join("scene.json");
        save_scene(&path, &SceneDocument::new()).unwrap();
        let base: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();

        let bad_cases = [
            serde_json::json!({"points": [], "color": [0.0, 1.0, 0.5]}),
            serde_json::json!({"points": [[1.0, 2.0]], "color": [0.0, 1.0, 0.5]}),
            serde_json::json!({"points": [[0.0, 0.0], [1.0, 1.0]], "color": [-0.1, 0.5, 0.5]}),
            serde_json::json!({"points": [[0.0, 0.0], [1.0, 1.0]], "color": [0.0, 1.2, 0.5]}),
            serde_json::json!({"points": [[0.0, 0.0], [1.0, 1.0]], "color": [0.0, -2.0, 0.5]}),
        ];
        for line in bad_cases {
            let mut value = base.clone();
            value["structural_lines"] = serde_json::json!([line]);
            std::fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();
            assert!(
                matches!(load_scene(&path), Err(SceneIoError::InvalidData(_))),
                "некорректная линия должна отклоняться: {line}"
            );
        }

        // NaN и бесконечности проверяются на уровне валидатора (JSON их не кодирует).
        for bad in [
            StructuralLineFile { points: vec![[f32::NAN, 0.0], [1.0, 1.0]], color: [0.0, 1.0, 0.5] },
            StructuralLineFile { points: vec![[0.0, 0.0], [f32::INFINITY, 1.0]], color: [0.0, 1.0, 0.5] },
            StructuralLineFile { points: vec![[0.0, 0.0], [1.0, 1.0]], color: [f32::NEG_INFINITY, 1.0, 0.5] },
            StructuralLineFile { points: vec![[0.0, 0.0], [1.0, 1.0]], color: [0.0, f32::NAN, 0.5] },
        ] {
            assert!(matches!(
                parse_structural_lines(vec![bad]),
                Err(SceneIoError::InvalidData(_))
            ));
        }
    }

    #[test]
    fn json_extension_added_only_when_missing() {
        assert_eq!(
            with_json_extension(PathBuf::from("my_scene")),
            PathBuf::from("my_scene.json")
        );
        assert_eq!(
            with_json_extension(PathBuf::from("my_scene.custom")),
            PathBuf::from("my_scene.custom")
        );
    }
}
