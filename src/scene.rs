/// Документ сцены редактора рельефа.
///
/// Документ описывает границы и содержимое сцены и существует независимо
/// от GPU-ресурсов (см. `docs/AI.md`, раздел 7): рендерер лишь отображает
/// его данные. XY — плоскость карты, Z — вертикальная ось вверх.
use glam::{Vec2, Vec3};
use std::path::PathBuf;
use std::sync::Arc;

use crate::baseline::Baseline;
use crate::mesh::{LineVertex, Vertex};
use crate::structural_lines::StructuralLine;
use crate::terrain::{DEFAULT_SURFACE_GRID_STEP, TerrainMesh, is_valid_surface_step};

/// Половина границы сцены по X и Y в метрах: сцена занимает `-2000…2000` м
/// по обеим осям (4 × 4 км). Центр сцены — начало координат.
pub const SCENE_HALF_EXTENT: f32 = 2000.0;

/// Высота плоскости сцены: поверхность, сетка и растровые слои лежат на Z = 0.
/// Порядок наложения обеспечивает рендерер, а не мировой подъём.
pub const SURFACE_Z: f32 = 0.0;

/// Лестница допустимых шагов координатной сетки в метрах (1-2-5 × 10ⁿ).
pub const GRID_STEP_LADDER: [f32; 11] = [
    1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0,
];

/// Целевое число строк сетки по вертикали поля зрения: шаг выбирается так,
/// чтобы сетка оставалась читаемой при любом масштабе камеры.
const GRID_LINES_IN_VIEW: f32 = 20.0;

/// Основные (более яркие) линии сетки идут через каждые `GRID_MAJOR_EVERY` шагов.
pub const GRID_MAJOR_EVERY: usize = 5;

const GRID_MINOR_COLOR: Vec3 = Vec3::new(0.32, 0.33, 0.37);
const GRID_MAJOR_COLOR: Vec3 = Vec3::new(0.52, 0.53, 0.58);

/// Максимальное число вершин сетки: минимальный шаг 1 м на всю сцену.
pub const MAX_GRID_VERTICES: usize = (2 * SCENE_HALF_EXTENT as usize + 1) * 4;

/// Сетка строится в квадратном окне вокруг камеры: столько клеток по
/// каждой оси от камеры, не больше; дальше сетка не генерируется вовсе.
pub const GRID_VIEW_CELLS: f32 = 50.0;
/// До этого расстояния (в клетках) линии непрозрачны; дальше прозрачность
/// падает линейно до [`GRID_MIN_ALPHA`] на границе окна [`GRID_VIEW_CELLS`].
pub const GRID_FADE_START_CELLS: f32 = 25.0;
/// Прозрачность линий на самой дальней видимой клетке.
pub const GRID_MIN_ALPHA: f32 = 0.15;

/// Прозрачность линии сетки на горизонтальном расстоянии `distance` от
/// камеры: 1 вблизи, линейное падение до [`GRID_MIN_ALPHA`] на границе
/// окна видимости (см. `GRID_FADE_START_CELLS` и `GRID_VIEW_CELLS`).
pub fn grid_fade_alpha(distance: f32, step: f32) -> f32 {
    let start = GRID_FADE_START_CELLS * step;
    let end = GRID_VIEW_CELLS * step;
    if distance <= start {
        1.0
    } else if distance >= end {
        GRID_MIN_ALPHA
    } else {
        let t = (distance - start) / (end - start);
        1.0 + (GRID_MIN_ALPHA - 1.0) * t
    }
}

/// Прямоугольная область в плоскости XY: окно видимости сетки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl Rect {
    pub const fn new(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Self {
        Self { min_x, min_y, max_x, max_y }
    }

    /// Квадрат с центром `(center_x, center_y)` и полушириной `half`.
    pub fn square(center_x: f32, center_y: f32, half: f32) -> Self {
        Self::new(center_x - half, center_y - half, center_x + half, center_y + half)
    }

    /// Пересечение областей; непересекающиеся области дают «пустой»
    /// прямоугольник (см. [`Rect::is_empty`]).
    pub fn intersect(&self, other: &Self) -> Self {
        Self::new(
            self.min_x.max(other.min_x),
            self.min_y.max(other.min_y),
            self.max_x.min(other.max_x),
            self.max_y.min(other.max_y),
        )
    }

    /// Не содержит ни одной точки с положительной площадью.
    pub fn is_empty(&self) -> bool {
        self.max_x <= self.min_x || self.max_y <= self.min_y
    }
}

/// Растровый слой: изображение, лежащее горизонтально над плоскостью XY.
/// Границы задают прямоугольник на карте (в метрах), в который вписано
/// изображение; высоту рельефа слой не меняет.
#[derive(Clone, Debug, PartialEq)]
pub struct RasterLayer {
    /// Отображаемое имя (по умолчанию — имя файла без расширения).
    pub name: String,
    /// Путь к исходному файлу; слой читается с диска, копия не хранится.
    pub path: PathBuf,
    /// Границы слоя в плоскости XY в метрах.
    pub bounds: Rect,
    /// Непрозрачность 0.0 (прозрачный) … 1.0 (непрозрачный).
    pub opacity: f32,
    /// Видим ли этот слой сам по себе (общая галочка слоя растров в документе
    /// может скрывать его независимо от этого флага).
    pub visible: bool,
    /// Угол поворота вокруг центра слоя вокруг оси Z в радианах: положительный
    /// — против часовой стрелки при взгляде сверху. Может накапливаться без
    /// ограничения диапазона.
    pub rotation: f32,
    /// Построенная базисная линия: две точки в долях полуразмера слоя,
    /// жёстко привязанные к картинке (`None`, пока линия не построена).
    pub baseline: Option<Baseline>,
    /// Разрешено ли масштабировать растр при перетаскивании квадратика
    /// базисной линии в общем режиме привязки (галочка карточки).
    pub baseline_scale: bool,
    /// Разрешено ли поворачивать растр при перетаскивании квадратика
    /// базисной линии в общем режиме привязки (галочка карточки).
    pub baseline_rotate: bool,
    /// Файл картинки не найден или не читается: слой рисуется плейсхолдером
    /// и помечается в панели (в файл сцены флаг не записывается — проверяется
    /// заново при загрузке).
    pub image_missing: bool,
}

impl RasterLayer {
    /// Исходные границы нового слоя: изображение `image_width` × `image_height`
    /// пикселей вписывается в квадрат шириной [`DEFAULT_RASTER_WIDTH`] м с
    /// сохранением пропорций и центром в начале координат.
    pub fn new(name: String, path: PathBuf, image_width: u32, image_height: u32) -> Self {
        let (width, height) =
            fit_rect_within(image_width, image_height, DEFAULT_RASTER_WIDTH);
        Self {
            name,
            path,
            bounds: Rect::new(-width * 0.5, -height * 0.5, width * 0.5, height * 0.5),
            opacity: 1.0,
            visible: true,
            rotation: 0.0,
            baseline: None,
            baseline_scale: true,
            baseline_rotate: true,
            image_missing: false,
        }
    }

    /// Прямоугольник с пропорциями изображения `width` × `height`, вписанный
    /// в квадрат со стороной `max_side`: большая сторона равна `max_side`,
    /// меньшая — пропорциональна.
    pub fn fit_bounds(image_width: u32, image_height: u32, max_side: f32) -> Rect {
        let (width, height) = fit_rect_within(image_width, image_height, max_side);
        Rect::new(-width * 0.5, -height * 0.5, width * 0.5, height * 0.5)
    }

    /// Устанавливает непрозрачность, clamp'я значение в диапазон 0.0…1.0.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    /// Непрозрачность, с которой слой рисуется на сцене: при выключенном
    /// режиме полупрозрачности все растры рисуются полностью непрозрачными
    /// (`1.0`), а настроенное значение `opacity` сохраняется.
    pub fn effective_opacity(&self, opacity_enabled: bool) -> f32 {
        if opacity_enabled { self.opacity } else { 1.0 }
    }

    /// Для сортировки в списке: номер слоя (с 1) и имя.
    pub fn list_label(&self, index: usize) -> String {
        format!("{}. {}", index + 1, self.name)
    }

    /// Центр прямоугольника слоя в плоскости XY — центр вращения и переноса.
    pub fn center(&self) -> Vec2 {
        Vec2::new(
            (self.bounds.min_x + self.bounds.max_x) * 0.5,
            (self.bounds.min_y + self.bounds.max_y) * 0.5,
        )
    }

    /// Полуразмеры неповёрнутого прямоугольника слоя по X и Y.
    pub fn half_size(&self) -> Vec2 {
        Vec2::new(
            (self.bounds.max_x - self.bounds.min_x) * 0.5,
            (self.bounds.max_y - self.bounds.min_y) * 0.5,
        )
    }

    /// Четыре повёрнутых угла слоя на высоте `SURFACE_Z` в порядке
    /// «низ-лево, низ-право, верх-право, верх-лево» неповёрнутого прямоугольника:
    /// тот же порядок, в котором кваду привязаны UV, поэтому картинка
    /// поворачивается вместе со своими углами и не отражается.
    pub fn quad_corners(&self) -> [Vec3; 4] {
        let half = self.half_size();
        let center = self.center();
        let local = [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            Vec2::new(half.x, half.y),
            Vec2::new(-half.x, half.y),
        ];
        let (sin, cos) = self.rotation.sin_cos();
        local.map(|corner| {
            let rotated = Vec2::new(
                corner.x * cos - corner.y * sin,
                corner.x * sin + corner.y * cos,
            );
            (center + rotated).extend(SURFACE_Z)
        })
    }

    /// Попадает ли точка XY в текущий (с учётом `rotation`) прямоугольник слоя:
    /// точка переводится в локальные оси слоя обратным поворотом.
    pub fn contains_point(&self, point: Vec2) -> bool {
        let offset = point - self.center();
        let (sin, cos) = self.rotation.sin_cos();
        let local = Vec2::new(
            offset.x * cos + offset.y * sin,
            -offset.x * sin + offset.y * cos,
        );
        let half = self.half_size();
        local.x.abs() <= half.x && local.y.abs() <= half.y
    }

    /// Сдвигает слой в плоскости XY на `(dx, dy)`: прямоугольные границы
    /// сдвигаются вместе с центром без изменения размеров и угла поворота.
    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.bounds.min_x += dx;
        self.bounds.max_x += dx;
        self.bounds.min_y += dy;
        self.bounds.max_y += dy;
    }

    /// Меняет полуразмеры прямоугольника вокруг неподвижного центра: границы
    /// пересчитываются симметрично относительно `center()`, угол не меняется.
    pub fn set_half_size(&mut self, half: Vec2) {
        let center = self.center();
        self.bounds = Rect::new(
            center.x - half.x,
            center.y - half.y,
            center.x + half.x,
            center.y + half.y,
        );
    }

    /// Устанавливает полуразмеры и центр прямоугольника одновременно (для жеста
    /// привязки, где центр сдвигается, чтобы удержать базисную точку на месте).
    pub fn set_center_and_half_size(&mut self, center: Vec2, half: Vec2) {
        self.bounds = Rect::new(
            center.x - half.x,
            center.y - half.y,
            center.x + half.x,
            center.y + half.y,
        );
    }

    /// Поворот в градусах, приведённый к диапазону `0…360` для отображения.
    pub fn rotation_degrees(&self) -> f32 {
        self.rotation.to_degrees().rem_euclid(360.0)
    }
}

/// Исходная ширина/высота растрового слоя на карте в метрах.
pub const DEFAULT_RASTER_WIDTH: f32 = 1000.0;

/// Стороны прямоугольника, в который вписано изображение `width` × `height`
/// с сохранением пропорций (большая сторона равна `max_side`).
fn fit_rect_within(width: u32, height: u32, max_side: f32) -> (f32, f32) {
    let width = width.max(1) as f64;
    let height = height.max(1) as f64;
    let scale = f64::from(max_side) / width.max(height);
    ((width * scale) as f32, (height * scale) as f32)
}

/// Пара соседних индексов `(нижний, верхний)` для перестановки слоя `index`
/// в списке `raster_layers` (где меньший индекс рисуется раньше/ниже, а
/// больший — позже/поверх). `up = true` поднимает слой на сцене и вверх в
/// списке панели (индекс документа растёт), `up = false` — опускает.
/// `None`: индекс вне списка или слой уже на краю порядка наложения.
pub fn raster_swap_pair(index: usize, len: usize, up: bool) -> Option<(usize, usize)> {
    if index >= len {
        return None;
    }
    if up {
        (index + 1 < len).then_some((index, index + 1))
    } else {
        index.checked_sub(1).map(|lower| (lower, index))
    }
}

/// Документ сцены: границы карты, исходное плоское содержимое и слои.
#[derive(Clone, Debug)]
pub struct SceneDocument {
    /// Половина размера сцены по X и Y в метрах.
    pub half_extent: f32,
    /// Показывать ли заливку поверхности (и прежний белый квадрат до построения
    /// сетки). Вместе с `show_wireframe` должна быть включена хотя бы одна из двух.
    pub show_surface: bool,
    /// Показывать ли каркас рёбер построенной треугольной сетки (поверх растров).
    pub show_wireframe: bool,
    /// Рисовать ли заливку поверхности поверх растров (`false` — под растрами).
    pub surface_above_rasters: bool,
    /// Непрозрачность белой заливки поверхности (`0.0..=1.0`).
    pub surface_opacity: f32,
    /// Шаг внутренних узлов триангуляции в метрах (применяется при построении).
    pub surface_grid_step: f32,
    /// Построенная треугольная сетка поверхности (`None`, пока не построена).
    /// Шарится через `Arc` между снимками истории без копирования геометрии.
    pub terrain: Option<Arc<TerrainMesh>>,
    /// Индексы встроенных в текущую сетку линий в `structural_lines` (по порядку
    /// записей `terrain.embedded_lines`). Хранится лёгким списком вне `Arc`,
    /// чтобы удаление невстроенной линии не клонировало геометрию сетки.
    pub embedded_line_indices: Vec<usize>,
    /// Показывать ли координатную сетку.
    pub show_grid: bool,
    /// Показывать ли растровые слои целиком (общая видимость слоя растров).
    pub show_rasters: bool,
    /// Включён ли режим полупрозрачности (применение `opacity` слоёв).
    /// По умолчанию выключен — все растры рисуются непрозрачными.
    pub raster_opacity_enabled: bool,
    /// Включён ли общий режим привязки по базисным линиям (общая галочка
    /// вкладки «Растры»): показ линий и квадратиков и захват их точек.
    pub baseline_mode_enabled: bool,
    /// Включён ли режим группового сдвига всех растров разом (кнопка в панели
    /// «Общие действия с растрами»): двигает центры всех слоёв, включая скрытые.
    pub group_move_enabled: bool,
    /// Показывать ли структурные линии и квадратики их вершин (галочка
    /// вкладки «Поверхность»). Снятие также скрывает их на сцене.
    pub show_structural_lines: bool,
    /// Растровые слои в порядке добавления: нижние — раньше в списке.
    pub raster_layers: Vec<RasterLayer>,
    /// Структурные линии в мировых координатах XY на `SURFACE_Z`: глобальны
    /// для сцены и не зависят от растровых слоёв.
    pub structural_lines: Vec<StructuralLine>,
}

impl PartialEq for SceneDocument {
    fn eq(&self, other: &Self) -> bool {
        let terrain_eq = match (&self.terrain, &other.terrain) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            (None, None) => true,
            _ => false,
        };
        self.half_extent == other.half_extent
            && self.show_surface == other.show_surface
            && self.show_wireframe == other.show_wireframe
            && self.surface_above_rasters == other.surface_above_rasters
            && self.surface_opacity == other.surface_opacity
            && self.surface_grid_step == other.surface_grid_step
            && terrain_eq
            && self.embedded_line_indices == other.embedded_line_indices
            && self.show_grid == other.show_grid
            && self.show_rasters == other.show_rasters
            && self.raster_opacity_enabled == other.raster_opacity_enabled
            && self.baseline_mode_enabled == other.baseline_mode_enabled
            && self.group_move_enabled == other.group_move_enabled
            && self.show_structural_lines == other.show_structural_lines
            && self.raster_layers == other.raster_layers
            && self.structural_lines == other.structural_lines
    }
}

impl Default for SceneDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneDocument {
    /// Новый документ с границами по умолчанию `-2000…2000` м по X и Y
    /// и без растровых слоёв.
    pub const fn new() -> Self {
        Self {
            half_extent: SCENE_HALF_EXTENT,
            show_surface: true,
            show_wireframe: false,
            surface_above_rasters: false,
            surface_opacity: 1.0,
            surface_grid_step: DEFAULT_SURFACE_GRID_STEP,
            terrain: None,
            embedded_line_indices: Vec::new(),
            show_grid: true,
            show_rasters: true,
            raster_opacity_enabled: false,
            baseline_mode_enabled: false,
            group_move_enabled: false,
            show_structural_lines: true,
            raster_layers: Vec::new(),
            structural_lines: Vec::new(),
        }
    }

    /// Встроена ли структурная линия в построенную сетку поверхности.
    pub fn is_structural_line_embedded(&self, line_index: usize) -> bool {
        self.terrain.is_some() && self.embedded_line_indices.contains(&line_index)
    }

    /// Построена ли сетка, но линии или шаг после построения изменились.
    pub fn is_surface_dirty(&self) -> bool {
        let Some(t) = &self.terrain else {
            return false;
        };
        t.built_grid_step != self.surface_grid_step
            || t.built_lines.len() != self.structural_lines.len()
            || t.built_lines
                .iter()
                .zip(&self.structural_lines)
                .any(|(a, b)| a.points != b.points)
    }

    /// Задаёт шаг сетки (валидируется диапазоном 20…500 м); невалидный шаг
    /// не меняет документ (`false`). Сама сетка при этом не перестраивается.
    pub fn set_surface_grid_step(&mut self, step: f32) -> bool {
        if !is_valid_surface_step(step) {
            return false;
        }
        self.surface_grid_step = step;
        true
    }

    /// Галочка «Сетка» (каркас): снять можно только если включена «Поверхность».
    pub fn set_surface_wireframe_visible(&mut self, visible: bool) -> bool {
        if !visible && !self.show_surface {
            return false;
        }
        self.show_wireframe = visible;
        true
    }

    /// Галочка «Поверхность» (заливка): снять можно только если включена «Сетка».
    pub fn set_surface_fill_visible(&mut self, visible: bool) -> bool {
        if !visible && !self.show_wireframe {
            return false;
        }
        self.show_surface = visible;
        true
    }

    /// Удаляет структурную линию по индексу (используется только для невстроенных
    /// линий — вызывающий проверяет `is_structural_line_embedded`). Геометрия
    /// сетки в `Arc` не клонируется и не меняется, перенумеровывается только
    /// лёгкий список `embedded_line_indices` в снимке документа.
    pub fn remove_structural_line(&mut self, index: usize) -> Option<StructuralLine> {
        if index >= self.structural_lines.len() {
            return None;
        }
        self.embedded_line_indices.retain(|&i| i != index);
        for line_index in &mut self.embedded_line_indices {
            if *line_index > index {
                *line_index -= 1;
            }
        }
        Some(self.structural_lines.remove(index))
    }

    /// Добавляет растровый слой; возвращает его индекс в списке.
    pub fn add_raster_layer(&mut self, layer: RasterLayer) -> usize {
        self.raster_layers.push(layer);
        self.raster_layers.len() - 1
    }

    /// Удаляет слой по индексу; `None`, если индекс вне списка.
    pub fn remove_raster_layer(&mut self, index: usize) -> Option<RasterLayer> {
        (index < self.raster_layers.len()).then(|| self.raster_layers.remove(index))
    }

    /// Устанавливает индивидуальную видимость слоя по индексу; `false`,
    /// если индекс вне списка (документ при этом не меняется).
    pub fn set_raster_layer_visible(&mut self, index: usize, visible: bool) -> bool {
        let Some(layer) = self.raster_layers.get_mut(index) else {
            return false;
        };
        layer.visible = visible;
        true
    }

    /// Переставляет слой `index` на одну позицию выше (`up = true`) или ниже
    /// на сцене вместе с его параметрами и флагами видимости. Возвращает
    /// `false` (и не меняет документ), если перестановка невозможна.
    pub fn move_raster_layer(&mut self, index: usize, up: bool) -> bool {
        let Some((a, b)) = raster_swap_pair(index, self.raster_layers.len(), up) else {
            return false;
        };
        self.raster_layers.swap(a, b);
        true
    }

    /// Рисуется ли слой с индексом сейчас: только когда включена и общая
    /// видимость растров, и собственная видимость слоя. Флаги не меняются.
    pub fn is_raster_layer_drawn(&self, index: usize) -> bool {
        self.show_rasters && self.raster_layers.get(index).is_some_and(|layer| layer.visible)
    }

    /// Размер сцены по X и Y в метрах (4 × 4 км по умолчанию).
    pub fn size(&self) -> f32 {
        2.0 * self.half_extent
    }

    /// Радиус сферы с центром в начале координат, описанной вокруг сцены;
    /// используется для наведения камеры на всю сцену.
    pub fn bounding_radius(&self) -> f32 {
        Vec2::splat(self.half_extent).length()
    }

    /// Лежит ли точка в границах сцены по X и Y.
    pub fn contains_xy(&self, point: Vec3) -> bool {
        point.x.abs() <= self.half_extent && point.y.abs() <= self.half_extent
    }

    /// Границы сцены в плоскости XY.
    pub fn bounds_rect(&self) -> Rect {
        Rect::square(0.0, 0.0, self.half_extent)
    }

    /// Индексы плоской поверхности: два треугольника по четырём углам.
    pub const SURFACE_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];

    /// Вершины плоской белой поверхности: углы сцены на высоте Z = 0,
    /// нормаль везде +Z (вверх).
    pub fn surface_vertices(&self) -> [Vertex; 4] {
        let extent = self.half_extent;
        let normal = Vec3::Z;
        [
            Vertex { position: Vec3::new(-extent, -extent, SURFACE_Z), normal },
            Vertex { position: Vec3::new(extent, -extent, SURFACE_Z), normal },
            Vertex { position: Vec3::new(extent, extent, SURFACE_Z), normal },
            Vertex { position: Vec3::new(-extent, extent, SURFACE_Z), normal },
        ]
    }

    /// Шаг сетки для заданной высоты камеры над поверхностью: ближайший шаг
    /// лестницы 1-2-5 × 10ⁿ, дающий около [`GRID_LINES_IN_VIEW`] строк в поле
    /// зрения. На высотах ниже 20 м шаг не опускается ниже 1 м.
    pub fn grid_step_for_height(&self, camera_height: f32) -> f32 {
        let target = camera_height.max(0.0) / GRID_LINES_IN_VIEW;
        GRID_STEP_LADDER
            .iter()
            .copied()
            .find(|&step| step >= target)
            .unwrap_or(GRID_STEP_LADDER[GRID_STEP_LADDER.len() - 1])
    }

    /// Вершины линий сетки шага `step` внутри области `region`
    /// (пересекается с границами сцены): линии проводятся на кратных шагу
    /// координатах, попадающих в область, и обрезаются её краями.
    /// Основные линии (через каждые [`GRID_MAJOR_EVERY`] шагов) ярче мелких.
    /// Все вершины лежат в плоскости `Z = 0` (см. [`SURFACE_Z`]), а
    /// прозрачность затухает с расстоянием (см. [`grid_fade_alpha`]):
    /// дальние клетки полупрозрачные.
    pub fn grid_lines(&self, step: f32, region: Rect, camera: Vec3) -> Vec<LineVertex> {
        debug_assert!(step >= 1.0, "шаг сетки меньше минимального шага буфера");
        debug_assert!(step <= self.half_extent, "шаг сетки больше сцены");
        let region = region.intersect(&self.bounds_rect());
        if region.is_empty() {
            return Vec::new();
        }
        let mut vertices = Vec::new();
        let mut push_line = |start: Vec3, end: Vec3, color: Vec3| {
            for point in [start, end] {
                let offset = point - camera;
                let horizontal = Vec2::new(offset.x, offset.y).length();
                let alpha = grid_fade_alpha(horizontal, step);
                vertices.push(LineVertex::new(
                    Vec3::new(point.x, point.y, SURFACE_Z),
                    color.extend(alpha),
                ));
            }
        };
        let major_color = |index: i64| {
            if index.rem_euclid(GRID_MAJOR_EVERY as i64) == 0 {
                GRID_MAJOR_COLOR
            } else {
                GRID_MINOR_COLOR
            }
        };
        // Линии вдоль X на фиксированной Y.
        let first = (region.min_y / step).ceil() as i64;
        let last = (region.max_y / step).floor() as i64;
        for index in first..=last {
            let offset = index as f32 * step;
            push_line(
                Vec3::new(region.min_x, offset, 0.0),
                Vec3::new(region.max_x, offset, 0.0),
                major_color(index),
            );
        }
        // Линии вдоль Y на фиксированной X.
        let first = (region.min_x / step).ceil() as i64;
        let last = (region.max_x / step).floor() as i64;
        for index in first..=last {
            let offset = index as f32 * step;
            push_line(
                Vec3::new(offset, region.min_y, 0.0),
                Vec3::new(offset, region.max_y, 0.0),
                major_color(index),
            );
        }
        vertices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{indices_are_valid, triangles_have_area};
    use std::path::Path;

    #[test]
    fn default_document_covers_four_kilometers() {
        let scene = SceneDocument::new();
        assert_eq!(scene.half_extent, 2000.0);
        assert_eq!(scene.size(), 4000.0);
        assert!(scene.contains_xy(Vec3::new(2000.0, -2000.0, 0.0)));
        assert!(scene.contains_xy(Vec3::ZERO));
        assert!(!scene.contains_xy(Vec3::new(2000.0005, 0.0, 0.0)));
        assert!(!scene.contains_xy(Vec3::new(0.0, -2000.001, 0.0)));
    }

    #[test]
    fn surface_is_flat_square_with_corners_at_bounds() {
        let scene = SceneDocument::new();
        let vertices = scene.surface_vertices();
        assert_eq!(vertices.len(), 4);
        let expected = [
            Vec3::new(-2000.0, -2000.0, 0.0),
            Vec3::new(2000.0, -2000.0, 0.0),
            Vec3::new(2000.0, 2000.0, 0.0),
            Vec3::new(-2000.0, 2000.0, 0.0),
        ];
        for (vertex, position) in vertices.iter().zip(expected) {
            assert_eq!(vertex.position, position);
            assert_eq!(vertex.normal, Vec3::Z);
        }
        assert!(indices_are_valid(&SceneDocument::SURFACE_INDICES, vertices.len()));
        assert!(triangles_have_area(&vertices, &SceneDocument::SURFACE_INDICES));
    }

    #[test]
    fn bounding_radius_reaches_scene_corners() {
        let scene = SceneDocument::new();
        let radius = scene.bounding_radius();
        assert!((radius - 2000.0 * std::f32::consts::SQRT_2).abs() < 1e-3);
        for vertex in scene.surface_vertices() {
            assert!(vertex.position.length() <= radius + 1e-3);
        }
    }

    #[test]
    fn grid_step_follows_ladder_and_grows_with_height() {
        let scene = SceneDocument::new();
        let mut previous = 0.0f32;
        for height in [0.0, 5.0, 19.9, 20.0, 20.1, 100.0, 999.0, 5000.0, 40_000.0] {
            let step = scene.grid_step_for_height(height);
            assert!(GRID_STEP_LADDER.contains(&step), "шаг вне лестницы: {step}");
            assert!(step >= previous, "шаг уменьшился с ростом высоты: {step} < {previous}");
            previous = step;
        }
        assert_eq!(scene.grid_step_for_height(0.0), 1.0);
        assert_eq!(scene.grid_step_for_height(19.9), 1.0);
        assert_eq!(scene.grid_step_for_height(20.0), 1.0);
        assert_eq!(scene.grid_step_for_height(20.1), 2.0);
        assert_eq!(scene.grid_step_for_height(100.0), 5.0);
        assert_eq!(scene.grid_step_for_height(999.0), 50.0);
        assert_eq!(scene.grid_step_for_height(5000.0), 500.0);
        assert_eq!(scene.grid_step_for_height(40_000.0), 2000.0);
    }

    #[test]
    fn grid_covers_scene_on_ladder_steps() {
        let scene = SceneDocument::new();
        // Камера высоко над центром: вершины далеко по горизонтали, но
        // построение сетки от неё не зависит.
        let camera = Vec3::new(0.0, 0.0, 10_000.0);
        for &step in &GRID_STEP_LADDER {
            let grid = scene.grid_lines(step, scene.bounds_rect(), camera);
            let lines_per_direction = (scene.size() / step) as usize + 1;
            assert_eq!(grid.len(), lines_per_direction * 4);
            assert!(grid.len().is_multiple_of(2), "каждая линия должна состоять из двух вершин");
            for vertex in &grid {
                assert_eq!(vertex.position[2], SURFACE_Z, "линия сетки отклонилась от Z = 0");
                assert!(scene.contains_xy(Vec3::from_array(vertex.position)));
                assert!((GRID_MIN_ALPHA..=1.0).contains(&vertex.color[3]));
                // Одна из координат лежит на линии сетки (кратна шагу).
                let on_grid = |value: f32| {
                    let rem = value.rem_euclid(step);
                    rem < 1e-4 || step - rem < 1e-4
                };
                assert!(
                    on_grid(vertex.position[0]) || on_grid(vertex.position[1]),
                    "вершина вне линий сетки: {:?}",
                    vertex.position
                );
            }
            // Основные линии ярче мелких и идут через каждые
            // GRID_MAJOR_EVERY шагов от начала координат.
            let major: Vec<&LineVertex> = grid
                .iter()
                .filter(|vertex| {
                    Vec3::from_array([vertex.color[0], vertex.color[1], vertex.color[2]])
                        == GRID_MAJOR_COLOR
                })
                .collect();
            let minor: Vec<&LineVertex> = grid
                .iter()
                .filter(|vertex| {
                    Vec3::from_array([vertex.color[0], vertex.color[1], vertex.color[2]])
                        == GRID_MINOR_COLOR
                })
                .collect();
            assert!(!major.is_empty(), "основные линии отсутствуют при шаге {step}");
            assert_eq!(major.len() + minor.len(), grid.len());
            let luminance = |vertex: &LineVertex| vertex.color[0] + vertex.color[1] + vertex.color[2];
            assert!(luminance(major[0]) > luminance(minor[0]));
            let expected_offsets: Vec<f32> = (0..)
                .map(|k| k as f32 * step * GRID_MAJOR_EVERY as f32)
                .take_while(|&offset| offset <= scene.half_extent + 1e-4)
                .collect();
            // Симметрично для отрицательных координат.
            let expected_count = (expected_offsets.len() * 2 - 1) * 4;
            assert_eq!(major.len(), expected_count);
            let matches_offset = |value: f32| {
                expected_offsets.iter().any(|&o| (value - o).abs() < 1e-3)
                    || expected_offsets.iter().any(|&o| (value + o).abs() < 1e-3)
            };
            for vertex in &major {
                assert!(
                    matches_offset(vertex.position[0]) || matches_offset(vertex.position[1]),
                    "основная линия не совпадает с лестницей шагов: {:?}",
                    vertex.position
                );
            }
        }
    }

    #[test]
    fn finest_grid_fits_preallocated_buffer() {
        let scene = SceneDocument::new();
        let camera = Vec3::new(0.0, 0.0, 100.0);
        assert_eq!(scene.grid_lines(1.0, scene.bounds_rect(), camera).len(), MAX_GRID_VERTICES);
    }

    #[test]
    fn grid_lines_stay_within_visible_region() {
        let scene = SceneDocument::new();
        let camera = Vec3::new(50.0, 50.0, 10.0);
        let region = Rect::new(0.0, 0.0, 100.0, 100.0);
        let grid = scene.grid_lines(10.0, region, camera);
        // Сетка 0…100 с шагом 10: 11 линий в каждом направлении.
        assert_eq!(grid.len(), 11 * 4);
        for vertex in &grid {
            assert!((0.0..=100.0).contains(&vertex.position[0]), "{:?}", vertex.position);
            assert!((0.0..=100.0).contains(&vertex.position[1]), "{:?}", vertex.position);
        }
    }

    #[test]
    fn grid_is_empty_outside_scene_bounds() {
        let scene = SceneDocument::new();
        let camera = Vec3::new(0.0, 0.0, 100.0);
        let outside = Rect::new(5000.0, 5000.0, 6000.0, 6000.0);
        assert!(scene.grid_lines(10.0, outside, camera).is_empty());
    }

    #[test]
    fn grid_fade_alpha_is_monotonic_and_clamped() {
        assert_eq!(grid_fade_alpha(0.0, 1.0), 1.0);
        assert_eq!(grid_fade_alpha(GRID_FADE_START_CELLS, 1.0), 1.0);
        assert_eq!(grid_fade_alpha(GRID_VIEW_CELLS, 1.0), GRID_MIN_ALPHA);
        assert_eq!(grid_fade_alpha(10_000.0, 1.0), GRID_MIN_ALPHA);
        let middle = grid_fade_alpha(37.5, 1.0);
        assert!((middle - 0.575).abs() < 1e-4, "середина затухания: {middle}");
        let mut previous = f32::INFINITY;
        for meters in 0..=500 {
            let alpha = grid_fade_alpha(meters as f32, 10.0);
            assert!(alpha <= previous, "затухание не монотонно на {meters} м");
            previous = alpha;
        }
    }

    #[test]
    fn grid_alpha_fades_with_camera_distance_and_stays_at_z0() {
        let scene = SceneDocument::new();
        // Камера над углом области: ближний угол непрозрачный, дальний —
        // полупрозрачный; оба лежат строго на Z = 0 без подъёма.
        let camera = Vec3::new(0.0, 0.0, 100.0);
        let region = Rect::new(0.0, 0.0, 50.0, 50.0);
        let grid = scene.grid_lines(1.0, region, camera);
        let near = grid
            .iter()
            .find(|vertex| Vec2::new(vertex.position[0], vertex.position[1]) == Vec2::ZERO)
            .expect("вершина у камеры");
        let far = grid
            .iter()
            .find(|vertex| Vec2::new(vertex.position[0], vertex.position[1]) == Vec2::splat(50.0))
            .expect("вершина на дальнем углу");
        assert!((near.color[3] - 1.0).abs() < 1e-6, "ближняя вершина прозрачна: {near:?}");
        assert!(
            (far.color[3] - GRID_MIN_ALPHA).abs() < 1e-6,
            "дальняя вершина непрозрачна: {far:?}"
        );
        assert_eq!(near.position[2], SURFACE_Z);
        assert_eq!(far.position[2], SURFACE_Z);
    }

    #[test]
    fn surface_and_grid_visibility_default_to_true() {
        let scene = SceneDocument::new();
        assert!(scene.show_surface);
        assert!(scene.show_grid);
        assert!(scene.show_rasters);
        assert_eq!(SURFACE_Z, 0.0);
    }

    #[test]
    fn raster_visibility_flags_are_independent_and_keep_layers() {
        let mut scene = SceneDocument::new();
        for name in ["а", "б"] {
            scene.add_raster_layer(RasterLayer::new(
                name.to_owned(),
                Path::new("a.png").to_path_buf(),
                100,
                100,
            ));
        }
        assert!(scene.is_raster_layer_drawn(0));
        assert!(scene.set_raster_layer_visible(0, false));
        assert!(!scene.is_raster_layer_drawn(0));
        assert!(scene.is_raster_layer_drawn(1));

        // Общая видимость скрывает все, но индивидуальные флаги не трогает.
        scene.show_rasters = false;
        assert!(!scene.is_raster_layer_drawn(0));
        assert!(!scene.is_raster_layer_drawn(1));
        assert!(!scene.raster_layers[0].visible);
        assert!(scene.raster_layers[1].visible);

        scene.show_rasters = true;
        assert!(!scene.is_raster_layer_drawn(0));
        assert!(scene.is_raster_layer_drawn(1));
        assert_eq!(scene.raster_layers.len(), 2);

        // Неверный индекс отклоняется без изменения документа.
        assert!(!scene.set_raster_layer_visible(5, false));
        assert!(scene.raster_layers[1].visible);
    }

    #[test]
    fn structural_lines_default_on_and_do_not_depend_on_raster_operations() {
        let mut scene = SceneDocument::new();
        assert!(scene.show_structural_lines);
        assert!(scene.structural_lines.is_empty());

        let line = StructuralLine {
            points: vec![Vec2::new(-1500.0, 0.0), Vec2::new(0.0, 200.0), Vec2::new(1500.0, -100.0)],
            color: crate::structural_lines::DEFAULT_STRUCTURAL_LINE_COLOR,
        };
        scene.structural_lines.push(line.clone());

        let mut layer = RasterLayer::new("а".to_owned(), Path::new("a.png").to_path_buf(), 100, 100);
        layer.rotation = 0.7;
        scene.add_raster_layer(layer);
        scene.raster_layers[0].translate(500.0, 300.0);
        scene.raster_layers[0].set_half_size(Vec2::new(100.0, 80.0));
        scene.raster_layers[0].rotation = 1.2;
        scene.set_raster_layer_visible(0, false);
        scene.show_rasters = false;
        scene.add_raster_layer(RasterLayer::new("б".to_owned(), Path::new("b.png").to_path_buf(), 100, 100));
        assert!(scene.move_raster_layer(0, true));
        let mut removed: Vec<String> = [
            scene.remove_raster_layer(1),
            scene.remove_raster_layer(0),
        ]
        .into_iter()
        .flatten()
        .map(|l| l.name)
        .collect();
        removed.sort();
        assert_eq!(removed, vec!["а".to_owned(), "б".to_owned()]);

        assert_eq!(scene.structural_lines, vec![line]);
        assert!(scene.show_structural_lines);
    }

    #[test]
    fn new_document_has_no_raster_layers() {
        let scene = SceneDocument::new();
        assert!(scene.raster_layers.is_empty());
    }

    #[test]
    fn raster_layer_default_bounds_preserve_aspect() {
        let layer = RasterLayer::new(
            "орто".to_owned(),
            Path::new("ortho.png").to_path_buf(),
            2000,
            1000,
        );
        assert_eq!(layer.name, "орто");
        assert_eq!(layer.path, Path::new("ortho.png"));
        assert_eq!(layer.opacity, 1.0);
        assert!(layer.visible);
        assert!(layer.baseline_scale && layer.baseline_rotate);
        assert!(!SceneDocument::new().baseline_mode_enabled);
        assert!(!SceneDocument::new().group_move_enabled);
        // Ширина — исходная 1000 м, высота пропорциональна (500 м), центр в нуле.
        assert!((layer.bounds.max_x - layer.bounds.min_x - DEFAULT_RASTER_WIDTH).abs() < 1e-3);
        assert!(
            (layer.bounds.max_y - layer.bounds.min_y - DEFAULT_RASTER_WIDTH * 0.5).abs() < 1e-3
        );
        assert!((layer.bounds.min_x + layer.bounds.max_x).abs() < 1e-6);
        assert!((layer.bounds.min_y + layer.bounds.max_y).abs() < 1e-6);
        // Квадратное изображение даёт квадратные границы.
        let square = RasterLayer::new("кв".to_owned(), Path::new("sq.png").to_path_buf(), 512, 512);
        assert!(
            (square.bounds.max_x - square.bounds.min_x - square.bounds.max_y + square.bounds.min_y)
                .abs()
                < 1e-3
        );
        // Вырожденные размеры не дают нулевой площади.
        let degenerate = RasterLayer::new("пусто".to_owned(), Path::new("e.png").to_path_buf(), 0, 0);
        assert!(!degenerate.bounds.is_empty());
    }

    #[test]
    fn raster_layer_opacity_is_clamped() {
        let mut layer =
            RasterLayer::new("а".to_owned(), Path::new("a.png").to_path_buf(), 10, 10);
        layer.set_opacity(1.5);
        assert_eq!(layer.opacity, 1.0);
        layer.set_opacity(-0.2);
        assert_eq!(layer.opacity, 0.0);
        layer.set_opacity(0.35);
        assert_eq!(layer.opacity, 0.35);
    }

    #[test]
    fn effective_opacity_depends_on_mode_and_scene_default_is_off() {
        let scene = SceneDocument::new();
        assert!(!scene.raster_opacity_enabled, "по умолчанию полупрозрачность выключена");

        let mut layer =
            RasterLayer::new("а".to_owned(), Path::new("a.png").to_path_buf(), 10, 10);
        assert_eq!(layer.effective_opacity(false), 1.0);
        assert_eq!(layer.effective_opacity(true), 1.0);
        layer.set_opacity(0.75);
        assert_eq!(layer.effective_opacity(false), 1.0, "режим выкл — рисуем непрозрачно");
        assert_eq!(layer.effective_opacity(true), 0.75, "режим вкл — применяем opacity");
        assert_eq!(layer.opacity, 0.75, "само значение сохраняется");
    }

    #[test]
    fn document_adds_and_removes_raster_layers_by_index() {
        let mut scene = SceneDocument::new();
        let first = scene.add_raster_layer(RasterLayer::new(
            "первый".to_owned(),
            Path::new("a.png").to_path_buf(),
            100,
            100,
        ));
        let second = scene.add_raster_layer(RasterLayer::new(
            "второй".to_owned(),
            Path::new("b.jpg").to_path_buf(),
            100,
            100,
        ));
        assert_eq!((first, second), (0, 1));
        assert_eq!(scene.raster_layers.len(), 2);
        assert_eq!(scene.remove_raster_layer(0).map(|layer| layer.name), Some("первый".to_owned()));
        assert_eq!(scene.raster_layers[0].name, "второй");
        assert_eq!(scene.remove_raster_layer(5), None);
        assert_eq!(scene.raster_layers.len(), 1);
    }

    #[test]
    fn raster_move_reorders_layers_and_respects_boundaries() {
        assert_eq!(raster_swap_pair(0, 3, true), Some((0, 1)));
        assert_eq!(raster_swap_pair(1, 3, true), Some((1, 2)));
        assert_eq!(raster_swap_pair(2, 3, true), None);
        assert_eq!(raster_swap_pair(0, 3, false), None);
        assert_eq!(raster_swap_pair(2, 3, false), Some((1, 2)));
        assert_eq!(raster_swap_pair(5, 3, true), None);
        assert_eq!(raster_swap_pair(0, 1, true), None);
        assert_eq!(raster_swap_pair(0, 0, false), None);

        let mut scene = SceneDocument::new();
        for (i, name) in ["низ", "середина", "верх"].into_iter().enumerate() {
            let mut layer = RasterLayer::new(
                name.to_owned(),
                Path::new("r.png").to_path_buf(),
                100,
                100,
            );
            layer.visible = i != 1;
            scene.add_raster_layer(layer);
        }

        assert!(scene.move_raster_layer(0, true));
        let names: Vec<&str> = scene.raster_layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["середина", "низ", "верх"]);
        // Слой с неизменным флагом видимости переехал вместе со своим индексом.
        assert!(!scene.raster_layers[0].visible, "середина осталась скрытой");
        assert!(scene.raster_layers[1].visible, "низ остался видимым");

        // Верхний на сцене (последний в raster_layers) выше не поднять.
        assert!(!scene.move_raster_layer(2, true));
        // Неверный индекс не меняет документ.
        assert!(!scene.move_raster_layer(7, false));

        assert!(scene.move_raster_layer(2, false));
        let names: Vec<&str> = scene.raster_layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["середина", "верх", "низ"]);
        assert!(!scene.move_raster_layer(0, false), "нижний ниже не опустить");
    }

    #[test]
    fn quad_corners_at_zero_rotation_match_bounds_on_z0() {
        let mut layer = RasterLayer::new(
            "орто".to_owned(),
            Path::new("a.png").to_path_buf(),
            200,
            100,
        );
        assert_eq!(layer.rotation, 0.0);
        layer.translate(30.0, -40.0);
        let expected = [
            Vec3::new(layer.bounds.min_x, layer.bounds.min_y, SURFACE_Z),
            Vec3::new(layer.bounds.max_x, layer.bounds.min_y, SURFACE_Z),
            Vec3::new(layer.bounds.max_x, layer.bounds.max_y, SURFACE_Z),
            Vec3::new(layer.bounds.min_x, layer.bounds.max_y, SURFACE_Z),
        ];
        assert_eq!(layer.quad_corners(), expected);
    }

    #[test]
    fn quad_corners_and_hit_test_respect_rotation_around_center() {
        // Прямоугольник 4×2 с центром (10, 20); поворот на 90° делает его 2×4.
        let mut layer = RasterLayer::new(
            "п".to_owned(),
            Path::new("a.png").to_path_buf(),
            4,
            2,
        );
        layer.bounds = Rect::new(-2.0, -1.0, 2.0, 1.0);
        layer.translate(10.0, 20.0);
        layer.rotation = std::f32::consts::FRAC_PI_2;

        let corners = layer.quad_corners();
        // Локальный «низ-лево» (-2, -1) при +90° уходит в (+1, -2) от центра.
        let expected = [
            Vec2::new(11.0, 18.0),
            Vec2::new(11.0, 22.0),
            Vec2::new(9.0, 22.0),
            Vec2::new(9.0, 18.0),
        ];
        for (corner, expected_xy) in corners.iter().zip(expected) {
            assert!((corner.truncate() - expected_xy).length() < 1e-4, "{corner:?}");
            assert_eq!(corner.z, SURFACE_Z);
        }

        assert!(!layer.bounds.is_empty());
        assert!(layer.contains_point(Vec2::new(10.0, 21.8)));
        assert!(layer.contains_point(Vec2::new(10.9, 20.0)));
        // Точка, попадающая в неповёрнутый прямоугольник, но не в повёрнутый.
        assert!(!layer.contains_point(Vec2::new(11.8, 20.0)));
        assert!(!layer.contains_point(Vec2::new(10.0, 23.0)));

        // Перенос повёрнутого слоя сдвигает границы и центр без смены размера.
        layer.translate(-5.0, 5.0);
        assert_eq!(layer.center(), Vec2::new(5.0, 25.0));
        assert_eq!(layer.bounds, Rect::new(3.0, 24.0, 7.0, 26.0));
        assert!(layer.contains_point(Vec2::new(5.0, 26.5)));
        assert_eq!(layer.rotation_degrees(), 90.0);

        // Отображение угла нормализуется в 0…360 без ограничения внутреннего.
        layer.rotation = -std::f32::consts::FRAC_PI_2;
        assert_eq!(layer.rotation_degrees(), 270.0);
        layer.rotation = 5.0 * std::f32::consts::PI * 0.5;
        assert!((layer.rotation_degrees() - 90.0).abs() < 1e-3);
    }

    #[test]
    fn rect_intersect_clips_and_empties() {        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, -5.0, 15.0, 5.0);
        assert_eq!(a.intersect(&b), Rect::new(5.0, 0.0, 10.0, 5.0));
        assert!(!a.intersect(&b).is_empty());
        let far = Rect::new(20.0, 20.0, 30.0, 30.0);
        assert!(a.intersect(&far).is_empty());
        // Сцена обрезает окно видимости своими границами.
        let scene = SceneDocument::new();
        let wide = Rect::new(-100_000.0, -100_000.0, 100_000.0, 100_000.0);
        assert_eq!(scene.bounds_rect().intersect(&wide), scene.bounds_rect());
    }
}
