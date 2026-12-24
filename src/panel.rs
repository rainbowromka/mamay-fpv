//! Контракт данных между движком и Tauri-панелью: DTO снимка состояния
//! сцены и ошибки выполнения команд панели.
//!
//! Панель не получает документ сцены целиком и не хранит его копию (см.
//! `docs/AI.md`, раздел 7): React отображает только `SceneSnapshot`,
//! построенный движком, и результаты конкретных вызовов. Все типы здесь
//! сериализуемы — Tauri-backend превращает их в JSON для событий и ответов.

use std::fmt;
use std::sync::mpsc;

use serde::Serialize;

use crate::raster::RasterError;
use crate::scene::{Rect, SceneDocument};

/// Прямоугольник границ слоя в плоскости XY в метрах.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RectDto {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl From<Rect> for RectDto {
    fn from(rect: Rect) -> Self {
        Self {
            min_x: rect.min_x,
            min_y: rect.min_y,
            max_x: rect.max_x,
            max_y: rect.max_y,
        }
    }
}

/// Растровый слой как его видит панель: только отображаемые данные.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RasterLayerDto {
    /// Индекс слоя в документе сцены (порядок отрисовки: нижние раньше).
    pub index: usize,
    /// Отображаемое имя (обычно имя файла без расширения).
    pub name: String,
    /// Путь к исходному файлу изображения.
    pub path: String,
    /// Непрозрачность 0.0 … 1.0.
    pub opacity: f32,
    /// Индивидуальная видимость слоя (собственная галочка растра).
    pub visible: bool,
    /// Границы слоя на карте в метрах.
    pub bounds: RectDto,
}

/// Снимок состояния сцены для панели: флаги видимости, слои и выбранный.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SceneSnapshot {
    pub show_surface: bool,
    pub show_grid: bool,
    pub show_rasters: bool,
    pub layers: Vec<RasterLayerDto>,
    pub selected: Option<usize>,
}

impl SceneSnapshot {
    /// Строит снимок из документа сцены и текущего выбранного индекса.
    pub fn from_document(scene: &SceneDocument, selected: Option<usize>) -> Self {
        let layers = scene
            .raster_layers
            .iter()
            .enumerate()
            .map(|(index, layer)| RasterLayerDto {
                index,
                name: layer.name.clone(),
                path: layer.path.display().to_string(),
                opacity: layer.opacity,
                visible: layer.visible,
                bounds: layer.bounds.into(),
            })
            .collect();
        Self {
            show_surface: scene.show_surface,
            show_grid: scene.show_grid,
            show_rasters: scene.show_rasters,
            layers,
            selected,
        }
    }
}

/// Ошибка выполнения команды панели в движке.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelError {
    /// Окно сцены и GPU-ресурсы ещё не созданы (панель командами не пользуется).
    NoSceneWindow,
    /// Индекс слоя вне списка документа.
    InvalidLayerIndex { index: usize },
    /// Ошибка загрузки растрового изображения.
    Raster(RasterError),
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSceneWindow => {
                write!(f, "окно сцены не создано: сначала дождитесь запуска движка")
            }
            Self::InvalidLayerIndex { index } => {
                write!(f, "слоя с индексом {index} нет в документе сцены")
            }
            Self::Raster(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for PanelError {}

impl From<RasterError> for PanelError {
    fn from(error: RasterError) -> Self {
        Self::Raster(error)
    }
}

/// Ответ движка на команду панели: свежий снимок состояния или ошибка.
pub type PanelReply = Result<SceneSnapshot, PanelError>;

/// Канал ответа на конкретный вызов панели. Движок отправляет в него
/// результат выполнения команды; Tauri-backend ждёт его на своей стороне
/// канала и возвращает через `invoke`.
pub type ReplySender = mpsc::Sender<PanelReply>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::RasterLayer;
    use std::path::Path;

    #[test]
    fn snapshot_lists_layers_in_document_order() {
        let mut scene = SceneDocument::new();
        scene.add_raster_layer(RasterLayer::new(
            "орто".to_owned(),
            Path::new("ortho.png").to_path_buf(),
            2000,
            1000,
        ));
        let mut second = RasterLayer::new(
            "карта".to_owned(),
            Path::new("map.jpg").to_path_buf(),
            800,
            600,
        );
        second.set_opacity(0.5);
        scene.add_raster_layer(second);

        let snapshot = SceneSnapshot::from_document(&scene, Some(1));
        assert!(snapshot.show_surface);
        assert!(snapshot.show_grid);
        assert!(snapshot.show_rasters);
        assert_eq!(snapshot.layers.len(), 2);
        assert_eq!(snapshot.layers[0].index, 0);
        assert_eq!(snapshot.layers[0].name, "орто");
        assert_eq!(snapshot.layers[0].path, "ortho.png");
        assert_eq!(snapshot.layers[0].opacity, 1.0);
        assert!(snapshot.layers[0].visible);
        assert_eq!(snapshot.layers[1].index, 1);
        assert_eq!(snapshot.layers[1].opacity, 0.5);
        assert_eq!(snapshot.selected, Some(1));
        // Границы первого слоя: 2000×1000 вписано в 1000 м по ширине.
        assert!((snapshot.layers[0].bounds.max_x - 500.0).abs() < 1e-3);
        assert!((snapshot.layers[0].bounds.max_y - 250.0).abs() < 1e-3);
    }

    #[test]
    fn snapshot_of_empty_scene_has_no_layers_and_no_selection() {
        let scene = SceneDocument::new();
        let snapshot = SceneSnapshot::from_document(&scene, None);
        assert!(snapshot.layers.is_empty());
        assert_eq!(snapshot.selected, None);
    }

    #[test]
    fn snapshot_serializes_to_expected_json_shape() {
        let mut scene = SceneDocument::new();
        scene.add_raster_layer(RasterLayer::new(
            "а".to_owned(),
            Path::new("a.png").to_path_buf(),
            100,
            100,
        ));
        let value = serde_json::to_value(SceneSnapshot::from_document(&scene, Some(0)))
            .expect("снимок сериализуется");
        assert_eq!(value["selected"], serde_json::json!(0));
        assert_eq!(value["show_surface"], serde_json::json!(true));
        assert_eq!(value["show_grid"], serde_json::json!(true));
        assert_eq!(value["show_rasters"], serde_json::json!(true));
        let layer = &value["layers"][0];
        assert_eq!(layer["index"], serde_json::json!(0));
        assert_eq!(layer["name"], serde_json::json!("а"));
        assert_eq!(layer["path"], serde_json::json!("a.png"));
        assert_eq!(layer["opacity"], serde_json::json!(1.0));
        assert_eq!(layer["visible"], serde_json::json!(true));
        assert!(layer["bounds"]["min_x"].is_number());
        assert!(layer["bounds"]["max_y"].is_number());
    }

    #[test]
    fn snapshot_reflects_surface_and_grid_visibility_flags() {
        let mut scene = SceneDocument::new();
        scene.show_surface = false;
        scene.show_grid = false;
        let snapshot = SceneSnapshot::from_document(&scene, None);
        assert!(!snapshot.show_surface);
        assert!(!snapshot.show_grid);
        let value = serde_json::to_value(&snapshot).expect("снимок сериализуется");
        assert_eq!(value["show_surface"], serde_json::json!(false));
        assert_eq!(value["show_grid"], serde_json::json!(false));
    }

    #[test]
    fn snapshot_reflects_raster_visibility_without_changing_layers_or_selection() {
        let mut scene = SceneDocument::new();
        for name in ["первый", "второй"] {
            scene.add_raster_layer(RasterLayer::new(
                name.to_owned(),
                Path::new("r.png").to_path_buf(),
                100,
                100,
            ));
        }
        scene.show_rasters = false;
        scene.set_raster_layer_visible(0, false);

        let snapshot = SceneSnapshot::from_document(&scene, Some(1));
        assert!(!snapshot.show_rasters);
        assert!(!snapshot.layers[0].visible);
        assert!(snapshot.layers[1].visible);
        assert_eq!(snapshot.layers.len(), 2);
        assert_eq!(snapshot.selected, Some(1));

        let value = serde_json::to_value(&snapshot).expect("снимок сериализуется");
        assert_eq!(value["show_rasters"], serde_json::json!(false));
        assert_eq!(value["layers"][0]["visible"], serde_json::json!(false));
        assert_eq!(value["layers"][1]["visible"], serde_json::json!(true));
    }

    #[test]
    fn panel_error_messages_are_readable() {
        assert!(PanelError::NoSceneWindow.to_string().contains("окно сцены"));
        let invalid = PanelError::InvalidLayerIndex { index: 7 }.to_string();
        assert!(invalid.contains('7'), "нет индекса: {invalid}");
        let raster = PanelError::from(RasterError::Io {
            path: Path::new("x.png").to_path_buf(),
            details: "нет доступа".to_owned(),
        });
        assert!(raster.to_string().contains("Не удалось прочитать"));
    }
}
