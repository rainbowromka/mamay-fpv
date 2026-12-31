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

use crate::baseline::BaselineStage;
use crate::group_transform::GroupScaleSession;
use crate::raster::RasterError;
use crate::raster_edit::RasterEditKind;
use crate::scene::{Rect, SceneDocument};
use crate::structural_lines::{StructuralLineDraft, color_to_hex};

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
    /// Границы слоя на карте в метрах (осевой прямоугольник до поворота).
    pub bounds: RectDto,
    /// Угол поворота вокруг центра в градусах, приведённый к `0…360`.
    pub rotation: f32,
    /// Построена ли у слоя базисная линия (квадратики и линия на сцене).
    pub has_baseline: bool,
    /// Галочка «Масштабировать» при перетаскивании точек базисной линии.
    pub baseline_scale: bool,
    /// Галочка «Поворачивать» при перетаскивании точек базисной линии.
    pub baseline_rotate: bool,
    /// Файл картинки не найден: на сцене рисуется плейсхолдер, карточка помечена.
    pub image_missing: bool,
}

/// Активный режим редактирования растра в снимке: какой инструмент включён
/// и на каком слое (индекс документа/GPU, не позиция в списке панели).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RasterEditModeDto {
    pub kind: RasterEditKind,
    pub layer: usize,
}

/// Активная постановка базисной линии в снимке: на каком слое (индекс документа)
/// и на каком шаге (`"point_a"` или `"point_b"`) находится ввод.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BaselinePlacementDto {
    pub layer: usize,
    pub stage: BaselineStage,
}

/// Состояние группового масштабирования по метрам в снимке: показывает панели,
/// идёт ли указание точек, поставлены ли точки и какова текущая длина отрезка
/// на сцене в метрах. `None` в `SceneSnapshot::group_scale` означает, что
/// сессия масштабирования не активна (маркеры на сцене не рисуются).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct GroupScaleDto {
    /// Идёт ли постановка точек (вторая точка ещё не поставлена).
    pub pointing: bool,
    /// Поставлена ли первая опорная точка.
    pub has_point_a: bool,
    /// Поставлены ли обе опорные точки (можно вводить метры и применять).
    pub has_points: bool,
    /// Текущая длина опорного отрезка на сцене в метрах (`null` без двух точек).
    pub length_meters: Option<f32>,
}

impl From<&GroupScaleSession> for GroupScaleDto {
    fn from(session: &GroupScaleSession) -> Self {
        Self {
            pointing: session.is_pointing(),
            has_point_a: session.a_world().is_some(),
            has_points: session.has_points(),
            length_meters: session.length_meters(),
        }
    }
}

/// Черновик структурной линии в снимке панели: число поставленных точек,
/// текущий цвет в виде `#rrggbb` и доступность кнопки «Сохранить».
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StructuralLineDraftDto {
    pub point_count: usize,
    pub color: String,
    pub can_save: bool,
}

impl From<&StructuralLineDraft> for StructuralLineDraftDto {
    fn from(draft: &StructuralLineDraft) -> Self {
        Self {
            point_count: draft.point_count(),
            color: color_to_hex(draft.color()),
            can_save: draft.can_finish(),
        }
    }
}

/// Активное продолжение выделенной линии в снимке панели: направление и число
/// точек, добавленных в текущей сессии продолжения.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct StructuralLineContinuationDto {
    pub from_start: bool,
    pub added_count: usize,
}

/// Выделенная структурная линия в снимке панели: индекс в документе, число
/// точек, текущий цвет `#rrggbb`, выбранная в ней вершина, доступность кнопки
/// «Удалить вершину» и активное продолжение (`None` вне продолжения).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SelectedStructuralLineDto {
    pub index: usize,
    pub point_count: usize,
    pub color: String,
    pub selected_vertex: Option<usize>,
    pub can_delete_vertex: bool,
    pub continuation: Option<StructuralLineContinuationDto>,
    /// Линия встроена в построенную поверхность: геометрия, цвет и удаление заблокированы.
    pub embedded: bool,
}

/// Снимок состояния сцены для панели: флаги видимости, слои, выбор и активный
/// режим редактирования растра.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SceneSnapshot {
    /// Галочка «Поверхность» (заливка поверхности / прежнего белого квадрата).
    pub show_surface: bool,
    /// Галочка «Сетка» (каркас рёбер построенной треугольной сетки поверх растров).
    pub show_wireframe: bool,
    /// Галочка «Поверх растров» (заливка поверхности поверх слоя растров).
    pub surface_above_rasters: bool,
    /// Непрозрачность заливки поверхности (0.0…1.0).
    pub surface_opacity: f32,
    /// Текущий шаг построения сетки в метрах.
    pub surface_grid_step: f32,
    /// Построена ли треугольная сетка поверхности.
    pub surface_built: bool,
    /// Построена сетка, но линии или шаг с момента построения изменились.
    pub surface_dirty: bool,
    pub surface_vertex_count: usize,
    pub surface_triangle_count: usize,
    pub show_grid: bool,
    pub show_rasters: bool,
    /// Включён ли общий режим привязки по базисным линиям (общая галочка вкладки «Растры»).
    pub baseline_mode_enabled: bool,
    /// Включён ли режим группового сдвига всех растров разом.
    pub group_move_enabled: bool,
    /// Включён ли режим полупрозрачности (при выключенном все растры 100% непрозрачны).
    pub raster_opacity_enabled: bool,
    /// Слои от верхнего на сцене к нижнему: верхний на сцене (рисуемый последним
    /// из `raster_layers`) стоит первым в списке панели. Поле `index` каждого
    /// DTO остаётся индексом документа/GPU для команд панели.
    pub layers: Vec<RasterLayerDto>,
    pub selected: Option<usize>,
    pub edit_mode: Option<RasterEditModeDto>,
    pub baseline_placement: Option<BaselinePlacementDto>,
    pub group_scale: Option<GroupScaleDto>,
    /// Показывать ли структурные линии (галочка вкладки «Поверхность»).
    pub show_structural_lines: bool,
    /// Активный черновик рисования структурной линии (`None` вне режима рисования).
    pub structural_line_draft: Option<StructuralLineDraftDto>,
    /// Выделенная для редактирования структурная линия (`None` вне выделения).
    pub selected_structural_line: Option<SelectedStructuralLineDto>,
    /// Путь к файлу сцены, если сцена уже сохранялась или загружалась.
    pub scene_path: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
}

impl SceneSnapshot {
    /// Строит снимок из документа сцены, выбранного индекса документа, активных
    /// режима редактирования растра, постановки базисной линии и группового масштаба.
    pub fn from_document(
        scene: &SceneDocument,
        selected: Option<usize>,
        edit_mode: Option<RasterEditModeDto>,
        baseline_placement: Option<BaselinePlacementDto>,
        group_scale: Option<GroupScaleDto>,
    ) -> Self {
        let layers = scene
            .raster_layers
            .iter()
            .enumerate()
            .rev()
            .map(|(index, layer)| RasterLayerDto {
                index,
                name: layer.name.clone(),
                path: layer.path.display().to_string(),
                opacity: layer.opacity,
                visible: layer.visible,
                bounds: layer.bounds.into(),
                rotation: layer.rotation_degrees(),
                has_baseline: layer.baseline.is_some(),
                baseline_scale: layer.baseline_scale,
                baseline_rotate: layer.baseline_rotate,
                image_missing: layer.image_missing,
            })
            .collect();
        let surface_vertex_count = scene.terrain.as_ref().map_or(0, |t| t.vertices.len());
        let surface_triangle_count = scene.terrain.as_ref().map_or(0, |t| t.triangle_count());
        Self {
            show_surface: scene.show_surface,
            show_wireframe: scene.show_wireframe,
            surface_above_rasters: scene.surface_above_rasters,
            surface_opacity: scene.surface_opacity,
            surface_grid_step: scene.surface_grid_step,
            surface_built: scene.terrain.is_some(),
            surface_dirty: scene.is_surface_dirty(),
            surface_vertex_count,
            surface_triangle_count,
            show_grid: scene.show_grid,
            show_rasters: scene.show_rasters,
            baseline_mode_enabled: scene.baseline_mode_enabled,
            group_move_enabled: scene.group_move_enabled,
            raster_opacity_enabled: scene.raster_opacity_enabled,
            layers,
            selected,
            edit_mode,
            baseline_placement,
            group_scale,
            show_structural_lines: scene.show_structural_lines,
            structural_line_draft: None,
            selected_structural_line: None,
            scene_path: None,
            can_undo: false,
            can_redo: false,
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
    /// Слой скрыт собственной или общей галочкой: редактирование мышью недоступно.
    LayerNotVisible { index: usize },
    /// Ошибка загрузки растрового изображения.
    Raster(RasterError),
    /// Нет двух опорных точек или введённое расстояние в метрах некорректно.
    InvalidGroupScaleInput,
    /// Ошибка сохранения или загрузки файла сцены.
    SceneIo(String),
    /// Структурные линии скрыты галочкой: рисование новой линии недоступно.
    StructuralLinesHidden,
    /// Некорректная строка цвета черновика (ожидается `#rrggbb`).
    InvalidStructuralLineColor,
    /// Шаг сетки поверхности вне допустимого диапазона или не число.
    InvalidSurfaceGridStep,
    /// Ошибка построения триангуляции поверхности.
    TerrainBuild(String),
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
            Self::LayerNotVisible { index } => {
                write!(f, "слой {index} скрыт: сначала включите его видимость")
            }
            Self::Raster(error) => write!(f, "{error}"),
            Self::InvalidGroupScaleInput => write!(
                f,
                "групповой масштаб не применён: укажите две разнесённые точки и введите положительное расстояние в метрах"
            ),
            Self::SceneIo(message) => write!(f, "{message}"),
            Self::StructuralLinesHidden => write!(
                f,
                "структурные линии скрыты: включите «Показывать структурные линии»"
            ),
            Self::InvalidStructuralLineColor => {
                write!(f, "некорректный цвет линии: ожидается формат #rrggbb")
            }
            Self::InvalidSurfaceGridStep => write!(
                f,
                "некорректный шаг сетки: введите число от {} до {} м",
                crate::terrain::MIN_SURFACE_GRID_STEP as u32,
                crate::terrain::MAX_SURFACE_GRID_STEP as u32
            ),
            Self::TerrainBuild(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for PanelError {}

impl From<RasterError> for PanelError {
    fn from(error: RasterError) -> Self {
        Self::Raster(error)
    }
}

impl From<crate::scene_io::SceneIoError> for PanelError {
    fn from(error: crate::scene_io::SceneIoError) -> Self {
        Self::SceneIo(error.to_string())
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
    fn snapshot_lists_top_layer_first_with_document_indices() {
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
        second.rotation = std::f32::consts::FRAC_PI_2;
        scene.add_raster_layer(second);

        let snapshot = SceneSnapshot::from_document(&scene, Some(0), None, None, None);
        assert!(snapshot.show_surface);
        assert!(snapshot.show_grid);
        assert!(snapshot.show_rasters);
        assert_eq!(snapshot.layers.len(), 2);
        // Первый в списке панели — последний добавленный (верхний на сцене),
        // но его индекс команды остаётся индексом документа.
        assert_eq!(snapshot.layers[0].index, 1);
        assert_eq!(snapshot.layers[0].name, "карта");
        assert_eq!(snapshot.layers[0].path, "map.jpg");
        assert_eq!(snapshot.layers[0].opacity, 0.5);
        assert_eq!(snapshot.layers[0].rotation, 90.0);
        assert!(snapshot.layers[0].visible);
        assert_eq!(snapshot.layers[1].index, 0);
        assert_eq!(snapshot.layers[1].name, "орто");
        assert_eq!(snapshot.layers[1].opacity, 1.0);
        assert_eq!(snapshot.layers[1].rotation, 0.0);
        assert!(!snapshot.raster_opacity_enabled, "по умолчанию режим полупрозрачности выключен");
        assert_eq!(snapshot.selected, Some(0));
        assert_eq!(snapshot.edit_mode, None);
        assert_eq!(snapshot.baseline_placement, None);
        assert!(!snapshot.layers[0].has_baseline);
        // Границы первого в документе слоя: 2000×1000 вписано в 1000 м по ширине.
        assert!((snapshot.layers[1].bounds.max_x - 500.0).abs() < 1e-3);
        assert!((snapshot.layers[1].bounds.max_y - 250.0).abs() < 1e-3);
    }

    #[test]
    fn snapshot_of_empty_scene_has_no_layers_and_no_selection() {
        let scene = SceneDocument::new();
        let snapshot = SceneSnapshot::from_document(&scene, None, None, None, None);
        assert!(snapshot.layers.is_empty());
        assert_eq!(snapshot.selected, None);
        assert_eq!(snapshot.edit_mode, None);
        assert_eq!(snapshot.group_scale, None);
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
        let edit_mode = Some(RasterEditModeDto { kind: RasterEditKind::Move, layer: 0 });
        let placement = Some(BaselinePlacementDto { layer: 0, stage: BaselineStage::PointB });
        let scale_session = {
            let mut session = GroupScaleSession::start();
            session.click(glam::Vec2::new(-50.0, 0.0), None);
            session.click(glam::Vec2::new(50.0, 0.0), Some(100.0));
            GroupScaleDto::from(&session)
        };
        let value = serde_json::to_value(SceneSnapshot::from_document(
            &scene,
            Some(0),
            edit_mode,
            placement,
            Some(scale_session),
        ))
        .expect("снимок сериализуется");
        assert_eq!(value["selected"], serde_json::json!(0));
        assert_eq!(value["show_surface"], serde_json::json!(true));
        assert_eq!(value["show_grid"], serde_json::json!(true));
        assert_eq!(value["show_rasters"], serde_json::json!(true));
        assert_eq!(value["baseline_mode_enabled"], serde_json::json!(false));
        assert_eq!(value["group_move_enabled"], serde_json::json!(false));
        assert_eq!(value["edit_mode"], serde_json::json!({"kind": "move", "layer": 0}));
        assert_eq!(
            value["baseline_placement"],
            serde_json::json!({"layer": 0, "stage": "point_b"})
        );
        assert_eq!(
            value["group_scale"],
            serde_json::json!({
                "pointing": false,
                "has_point_a": true,
                "has_points": true,
                "length_meters": 100.0,
            })
        );
        let layer = &value["layers"][0];
        assert_eq!(layer["index"], serde_json::json!(0));
        assert_eq!(layer["name"], serde_json::json!("а"));
        assert_eq!(layer["path"], serde_json::json!("a.png"));
        assert_eq!(layer["opacity"], serde_json::json!(1.0));
        assert_eq!(layer["visible"], serde_json::json!(true));
        assert_eq!(layer["rotation"], serde_json::json!(0.0));
        assert_eq!(layer["has_baseline"], serde_json::json!(false));
        assert_eq!(layer["baseline_scale"], serde_json::json!(true));
        assert_eq!(layer["baseline_rotate"], serde_json::json!(true));
        assert!(layer["bounds"]["min_x"].is_number());
        assert!(layer["bounds"]["max_y"].is_number());

        let idle = serde_json::to_value(SceneSnapshot::from_document(&scene, None, None, None, None)).unwrap();
        assert_eq!(idle["edit_mode"], serde_json::Value::Null);
        assert_eq!(idle["baseline_placement"], serde_json::Value::Null);
        assert_eq!(idle["group_scale"], serde_json::Value::Null);

        assert_eq!(value["show_structural_lines"], serde_json::json!(true));
        assert_eq!(value["structural_line_draft"], serde_json::Value::Null);
        assert_eq!(value["selected_structural_line"], serde_json::Value::Null);

        let selected_dto = SelectedStructuralLineDto {
            index: 3,
            point_count: 4,
            color: "#00e5b0".to_owned(),
            selected_vertex: Some(2),
            can_delete_vertex: true,
            continuation: None,
            embedded: false,
        };
        assert_eq!(
            serde_json::to_value(&selected_dto).unwrap(),
            serde_json::json!({
                "index": 3,
                "point_count": 4,
                "color": "#00e5b0",
                "selected_vertex": 2,
                "can_delete_vertex": true,
                "continuation": null,
                "embedded": false,
            })
        );

        let continuing_dto = SelectedStructuralLineDto {
            point_count: 5,
            continuation: Some(StructuralLineContinuationDto {
                from_start: true,
                added_count: 1,
            }),
            ..selected_dto
        };
        assert_eq!(
            serde_json::to_value(&continuing_dto).unwrap(),
            serde_json::json!({
                "index": 3,
                "point_count": 5,
                "color": "#00e5b0",
                "selected_vertex": 2,
                "can_delete_vertex": true,
                "continuation": {"from_start": true, "added_count": 1},
                "embedded": false,
            })
        );

        let mut draft = StructuralLineDraft::new();
        let draft_dto = StructuralLineDraftDto::from(&draft);
        assert_eq!(draft_dto.point_count, 0);
        assert_eq!(draft_dto.color, "#00e5b0");
        assert!(!draft_dto.can_save);
        draft.add_point(glam::Vec2::ZERO, None);
        draft.add_point(glam::Vec2::new(50.0, 0.0), Some(20.0));
        let draft_dto = StructuralLineDraftDto::from(&draft);
        assert_eq!(draft_dto.point_count, 2);
        assert!(draft_dto.can_save);
        assert_eq!(
            serde_json::to_value(&draft_dto).unwrap(),
            serde_json::json!({"point_count": 2, "color": "#00e5b0", "can_save": true})
        );

        let mut group_scene = scene.clone();
        group_scene.group_move_enabled = true;
        let group_value = serde_json::to_value(SceneSnapshot::from_document(
            &group_scene,
            None,
            None,
            None,
            None,
        ))
        .unwrap();
        assert_eq!(group_value["group_move_enabled"], serde_json::json!(true));
        assert_eq!(serde_json::to_value(BaselineStage::PointA).unwrap(), serde_json::json!("point_a"));
    }

    #[test]
    fn snapshot_reflects_surface_and_grid_visibility_flags() {
        let mut scene = SceneDocument::new();
        scene.show_surface = false;
        scene.show_grid = false;
        let snapshot = SceneSnapshot::from_document(&scene, None, None, None, None);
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

        let snapshot = SceneSnapshot::from_document(&scene, Some(1), None, None, None);
        assert!(!snapshot.show_rasters);
        assert!(snapshot.layers[0].visible);
        assert!(!snapshot.layers[1].visible);
        assert_eq!(snapshot.layers[0].index, 1);
        assert_eq!(snapshot.layers[1].index, 0);
        assert_eq!(snapshot.layers.len(), 2);
        assert_eq!(snapshot.selected, Some(1));

        let value = serde_json::to_value(&snapshot).expect("снимок сериализуется");
        assert_eq!(value["show_rasters"], serde_json::json!(false));
        assert_eq!(value["layers"][0]["visible"], serde_json::json!(true));
        assert_eq!(value["layers"][1]["visible"], serde_json::json!(false));
    }

    #[test]
    fn panel_error_messages_are_readable() {
        assert!(PanelError::NoSceneWindow.to_string().contains("окно сцены"));
        let invalid = PanelError::InvalidLayerIndex { index: 7 }.to_string();
        assert!(invalid.contains('7'), "нет индекса: {invalid}");
        let hidden = PanelError::LayerNotVisible { index: 2 }.to_string();
        assert!(hidden.contains('2') && hidden.contains("скрыт"), "текст: {hidden}");
        assert!(PanelError::StructuralLinesHidden.to_string().contains("Показывать структурные линии"));
        assert!(PanelError::InvalidStructuralLineColor.to_string().contains("#rrggbb"));
        let raster = PanelError::from(RasterError::Io {
            path: Path::new("x.png").to_path_buf(),
            details: "нет доступа".to_owned(),
        });
        assert!(raster.to_string().contains("Не удалось прочитать"));
        let scale_err = PanelError::InvalidGroupScaleInput.to_string();
        assert!(scale_err.contains("положительное") && scale_err.contains("метрах"));
    }
}
