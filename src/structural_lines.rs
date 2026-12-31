//! Структурные линии рельефа и сессия их рисования на плоскости `Z = 0`.
//!
//! Линия хранит точки в мировых координатах XY (`Vec2`, высота `SURFACE_Z`) и
//! цвет RGB. Она не привязана к растровым слоям: перемещение, поворот, масштаб,
//! скрытие и удаление растров на неё не влияют. Типов линий (гребень/ручей/перегиб)
//! нет.

use glam::{Vec2, Vec3};

use crate::baseline;
use crate::camera::Camera;
use crate::mesh::LineVertex;
use crate::scene::SURFACE_Z;

/// Цвет новой линии по умолчанию — бирюзовый `#00E5B0` (отличается от голубого
/// `BASELINE_COLOR` базисных линий).
pub const DEFAULT_STRUCTURAL_LINE_COLOR: Vec3 =
    Vec3::new(0.0, 229.0 / 255.0, 176.0 / 255.0);

/// Минимальная экранная дистанция от предыдущей поставленной точки до новой в
/// физических пикселях: более близкий клик игнорируется при любом зуме.
pub const MIN_POINT_DISTANCE_PX: f32 = 10.0;

/// Сторона пустого квадратика вершины в экранных пикселях (не зависит от зума).
pub const SQUARE_SIDE_PX: f32 = baseline::SQUARE_SIDE_PX;

/// Альфа сегмента предпросмотра от последней точки черновика к курсору.
pub const PREVIEW_ALPHA: f32 = 0.45;

/// Порог попадания клика по сегменту в экранных пикселях.
pub const SEGMENT_HIT_PX: f32 = 6.0;

/// Половина стороны зоны захвата квадратика вершины: 6 пикселей (зона 12×12 px).
pub const HIT_HALF_SIZE_PX: f32 = baseline::HIT_HALF_SIZE_PX;

/// Цвет квадратиков вершин выделенной линии — ярко-оранжевый `#FFB300`
/// (сегменты при этом остаются в цвете самой линии).
pub const SELECTION_SQUARE_COLOR: Vec3 = Vec3::new(1.0, 179.0 / 255.0, 0.0);

/// Цвет квадратика выбранной вершины — красный.
pub const SELECTED_VERTEX_COLOR: Vec3 = Vec3::new(1.0, 0.12, 0.1);

/// Экранная сторона квадратика вершины выделенной линии в пикселях.
pub const SELECTED_SQUARE_SIDE_PX: f32 = 7.0;

/// Экранная сторона квадратика выбранной вершины в пикселях.
pub const SELECTED_VERTEX_SIDE_PX: f32 = 9.0;

/// Сохранённая структурная линия: мировые точки XY и цвет RGB (`0..=1`).
#[derive(Clone, Debug, PartialEq)]
pub struct StructuralLine {
    pub points: Vec<Vec2>,
    pub color: Vec3,
}

/// Сессия рисования структурной линии: поставленные мировые точки и текущий
/// цвет. Хранится в `App`, а не в документе: в `SceneDocument` попадает только
/// сохранённая линия одним шагом истории.
#[derive(Clone, Debug, PartialEq)]
pub struct StructuralLineDraft {
    points: Vec<Vec2>,
    color: Vec3,
}

impl Default for StructuralLineDraft {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            color: DEFAULT_STRUCTURAL_LINE_COLOR,
        }
    }
}

impl StructuralLineDraft {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn points(&self) -> &[Vec2] {
        &self.points
    }

    pub fn point_count(&self) -> usize {
        self.points.len()
    }

    pub fn color(&self) -> Vec3 {
        self.color
    }

    /// Меняет текущий цвет черновика (и всех его сегментов); неконечный цвет
    /// игнорируется.
    pub fn set_color(&mut self, color: Vec3) {
        if color.is_finite() {
            self.color = color;
        }
    }

    /// Добавляет мировую точку XY: первая ставится сразу, следующие — только
    /// не ближе [`MIN_POINT_DISTANCE_PX`] экранных пикселей к предыдущей
    /// (`screen_distance_px` — экранное расстояние от предыдущей точки до
    /// курсора). Возвращает `true`, если точка поставлена.
    pub fn add_point(&mut self, point_world: Vec2, screen_distance_px: Option<f32>) -> bool {
        if !point_world.is_finite() {
            return false;
        }
        if !self.points.is_empty()
            && !screen_distance_px.is_some_and(|d| d.is_finite() && d >= MIN_POINT_DISTANCE_PX)
        {
            return false;
        }
        self.points.push(Vec2::new(point_world.x, point_world.y));
        true
    }

    /// Удаляет последнюю поставленную точку (`Backspace`); можно удалить все
    /// до нуля — сессия при этом продолжается. `false`, если точек не было.
    pub fn pop_point(&mut self) -> bool {
        self.points.pop().is_some()
    }

    /// Линию можно сохранить, когда поставлено не меньше 2 точек.
    pub fn can_finish(&self) -> bool {
        self.points.len() >= 2
    }

    /// Собирает итоговую линию из черновика (`None`, пока точек меньше 2).
    pub fn to_line(&self) -> Option<StructuralLine> {
        if !self.can_finish() {
            return None;
        }
        Some(StructuralLine {
            points: self.points.clone(),
            color: self.color,
        })
    }
}

/// Переводит RGB `0..=1` в строку `#rrggbb` (нижний регистр) для `<input type="color">`.
pub fn color_to_hex(color: Vec3) -> String {
    let channel = |c: f32| -> u32 { (c.clamp(0.0, 1.0) * 255.0).round() as u32 };
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.x),
        channel(color.y),
        channel(color.z)
    )
}

/// Разбирает цвет из `<input type="color">` (`#rrggbb` или `rrggbb` в любом
/// регистре) в RGB `0..=1`. Некорректная строка даёт `None`.
pub fn color_from_hex(hex: &str) -> Option<Vec3> {
    let hex = hex.trim();
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let r = ((value >> 16) & 0xff) as f32 / 255.0;
    let g = ((value >> 8) & 0xff) as f32 / 255.0;
    let b = (value & 0xff) as f32 / 255.0;
    Some(Vec3::new(r, g, b))
}

/// Экранное расстояние в пикселях от мировой точки `world` (проекция на `SURFACE_Z`)
/// до экранной позиции курсора `cursor_screen`; `None`, если точка за камерой
/// или размер вьюпорта нулевой.
pub fn screen_distance_px(
    camera: &Camera,
    viewport: (u32, u32),
    world: Vec2,
    cursor_screen: (f32, f32),
) -> Option<f32> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let (sx, sy) =
        camera.world_to_screen(aspect, width as f32, height as f32, world.extend(SURFACE_Z))?;
    Some((cursor_screen.0 - sx).hypot(cursor_screen.1 - sy))
}

/// Попадание курсора в выделенную/выбираемую структурную линию.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralLineHit {
    Vertex { line: usize, point: usize },
    Segment { line: usize, segment: usize },
}

impl StructuralLineHit {
    pub fn line_index(self) -> usize {
        match self {
            Self::Vertex { line, .. } | Self::Segment { line, .. } => line,
        }
    }
}

/// Выделение линии (и необязательной конкретной вершины) для оверлея.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructuralLineHighlight {
    pub line: usize,
    pub vertex: Option<usize>,
}

/// Что и с какого смещения тащится мышью в текущем жесте перетаскивания.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralLineDragKind {
    Vertex(usize),
    WholeLine,
}

/// Активный жест перетаскивания выделенной линии (существует, пока зажата ЛКМ).
/// Хранит исходные точки линии на момент нажатия для точного пересчёта по
/// дельте курсора и отката по `Esc`/потере фокуса.
#[derive(Clone, Debug, PartialEq)]
pub struct StructuralLineDrag {
    pub line_index: usize,
    pub kind: StructuralLineDragKind,
    pub start_ground: Vec2,
    pub original_points: Vec<Vec2>,
}

/// Сессия продолжения выделенной структурной линии: точки пишутся сразу в
/// документ, а `original_len` запоминает длину линии на входе и не даёт
/// `Backspace` удалять исходные вершины.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructuralLineContinuation {
    pub from_start: bool,
    pub original_len: usize,
}

impl StructuralLineContinuation {
    pub fn new(from_start: bool, current_len: usize) -> Self {
        Self {
            from_start,
            original_len: current_len,
        }
    }

    pub fn added_count(&self, point_count: usize) -> usize {
        point_count.saturating_sub(self.original_len)
    }

    /// Активный конец, к которому пристраиваются новые точки и от которого
    /// рисуется предпросмотр: первая точка при `from_start`, последняя иначе.
    pub fn active_end(&self, points: &[Vec2]) -> Option<Vec2> {
        if self.from_start {
            points.first().copied()
        } else {
            points.last().copied()
        }
    }

    pub fn insert_point(&self, points: &mut Vec<Vec2>, point: Vec2) {
        if self.from_start {
            points.insert(0, point);
        } else {
            points.push(point);
        }
    }

    /// Удаляет последнюю точку, добавленную в этом продолжении (индекс 0 при
    /// `from_start`, последний иначе). Исходные `original_len` точек не трогает.
    pub fn remove_last_added(&self, points: &mut Vec<Vec2>) -> bool {
        if points.len() <= self.original_len || points.is_empty() {
            return false;
        }
        if self.from_start {
            points.remove(0);
        } else {
            points.pop();
        }
        true
    }
}

/// Решение для клавиши `Insert` по курсору на выделенной линии.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InsertKeyAction {
    StartContinuation { from_start: bool },
    InsertVertex { segment: usize, point: Vec2 },
}

/// Вычисляет действие `Insert` для точек выделенной линии в экранных пикселях:
/// сначала зоны 12×12 px первой/последней вершины (ближайшая при пересечении —
/// продолжение от начала/конца), затем ближайший сегмент в пределах
/// `SEGMENT_HIT_PX` (вставка спроецированной на отрезок точки курсора `ground`).
/// Если спроецированная точка на экране ближе `MIN_POINT_DISTANCE_PX` к концу
/// отрезка, вставка отклоняется.
pub fn insert_action_for_line(
    points: &[Vec2],
    camera: &Camera,
    viewport: (u32, u32),
    cursor: (f32, f32),
    ground: Option<Vec2>,
) -> Option<InsertKeyAction> {
    let (width, height) = viewport;
    if points.len() < 2 || width == 0 || height == 0 || !cursor.0.is_finite() || !cursor.1.is_finite() {
        return None;
    }
    let w = width as f32;
    let h = height as f32;
    let aspect = w / h;
    let to_screen = |p: Vec2| camera.world_to_screen(aspect, w, h, p.extend(SURFACE_Z));

    let first_screen = to_screen(points[0])?;
    let last_screen = to_screen(points[points.len() - 1])?;
    let mut best_end: Option<(bool, f32)> = None;
    for (from_start, screen) in [(true, first_screen), (false, last_screen)] {
        let dx = cursor.0 - screen.0;
        let dy = cursor.1 - screen.1;
        if dx.abs() <= HIT_HALF_SIZE_PX && dy.abs() <= HIT_HALF_SIZE_PX {
            let dist_sq = dx * dx + dy * dy;
            if best_end.is_none_or(|(_, best)| dist_sq < best) {
                best_end = Some((from_start, dist_sq));
            }
        }
    }
    if let Some((from_start, _)) = best_end {
        return Some(InsertKeyAction::StartContinuation { from_start });
    }

    let ground = ground.filter(|g| g.is_finite())?;
    let screens: Vec<Option<(f32, f32)>> =
        points.iter().map(|&p| to_screen(p)).collect();
    let mut best_segment: Option<(usize, f32)> = None;
    for seg_index in 0..points.len() - 1 {
        let (Some(a_s), Some(b_s)) = (screens[seg_index], screens[seg_index + 1]) else {
            continue;
        };
        let dist = screen_point_segment_distance(cursor, a_s, b_s);
        if dist <= SEGMENT_HIT_PX && best_segment.is_none_or(|(_, best)| dist < best) {
            best_segment = Some((seg_index, dist));
        }
    }
    let (segment, _) = best_segment?;
    let a = points[segment];
    let b = points[segment + 1];
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= 1e-12 {
        return None;
    }
    let t = ((ground - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let projected = a + ab * t;
    let p_screen = to_screen(projected)?;
    let (a_s, b_s) = (screens[segment]?, screens[segment + 1]?);
    let da = (p_screen.0 - a_s.0).hypot(p_screen.1 - a_s.1);
    let db = (p_screen.0 - b_s.0).hypot(p_screen.1 - b_s.1);
    if da < MIN_POINT_DISTANCE_PX || db < MIN_POINT_DISTANCE_PX {
        return None;
    }
    Some(InsertKeyAction::InsertVertex {
        segment,
        point: projected,
    })
}

/// Экранное расстояние от точки `p` до отрезка `a`–`b` в пикселях.
pub fn screen_point_segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let ab = (b.0 - a.0, b.1 - a.1);
    let len_sq = ab.0 * ab.0 + ab.1 * ab.1;
    if len_sq <= 1e-12 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * ab.0 + (p.1 - a.1) * ab.1) / len_sq).clamp(0.0, 1.0);
    let cx = a.0 + t * ab.0;
    let cy = a.1 + t * ab.1;
    (p.0 - cx).hypot(p.1 - cy)
}

/// Выбирает структурную линию под курсором в экранных пикселях: сначала ищет
/// ближайшую по центру квадратика вершину внутри зоны 12×12 px (приоритет
/// вершины над сегментом), затем ближайший сегмент в пределах `SEGMENT_HIT_PX`.
/// Точки за камерой и сегменты с концом за камерой пропускаются.
pub fn pick_structural_line(
    lines: &[StructuralLine],
    camera: &Camera,
    viewport: (u32, u32),
    cursor: (f32, f32),
) -> Option<StructuralLineHit> {
    let (width, height) = viewport;
    if width == 0 || height == 0 || !cursor.0.is_finite() || !cursor.1.is_finite() {
        return None;
    }
    let w = width as f32;
    let h = height as f32;
    let aspect = w / h;
    let to_screen = |p: Vec2| camera.world_to_screen(aspect, w, h, p.extend(SURFACE_Z));

    let mut best_vertex: Option<(usize, usize, f32)> = None;
    for (line_index, line) in lines.iter().enumerate() {
        for (point_index, &point) in line.points.iter().enumerate() {
            if !point.is_finite() {
                continue;
            }
            let Some(screen) = to_screen(point) else {
                continue;
            };
            let dx = cursor.0 - screen.0;
            let dy = cursor.1 - screen.1;
            if dx.abs() <= HIT_HALF_SIZE_PX && dy.abs() <= HIT_HALF_SIZE_PX {
                let dist_sq = dx * dx + dy * dy;
                if best_vertex.is_none_or(|(_, _, best)| dist_sq < best) {
                    best_vertex = Some((line_index, point_index, dist_sq));
                }
            }
        }
    }
    if let Some((line, point, _)) = best_vertex {
        return Some(StructuralLineHit::Vertex { line, point });
    }

    let mut best_segment: Option<(usize, usize, f32)> = None;
    for (line_index, line) in lines.iter().enumerate() {
        let screens: Vec<Option<(f32, f32)>> = line
            .points
            .iter()
            .map(|&p| {
                if p.is_finite() {
                    to_screen(p)
                } else {
                    None
                }
            })
            .collect();
        for (seg_index, pair) in screens.windows(2).enumerate() {
            let (Some(a), Some(b)) = (pair[0], pair[1]) else {
                continue;
            };
            let dist = screen_point_segment_distance(cursor, a, b);
            if dist <= SEGMENT_HIT_PX && best_segment.is_none_or(|(_, _, best)| dist < best) {
                best_segment = Some((line_index, seg_index, dist));
            }
        }
    }
    best_segment.map(|(line, segment, _)| StructuralLineHit::Segment { line, segment })
}

fn segments_between(points: &[Vec2]) -> Vec<(Vec2, Vec2)> {
    points.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Вершины оверлея структурных линий для `LineList` на высоте `SURFACE_Z`:
/// 1. поставленные сегменты сохранённых линий и черновика (альфа 1, цвет линии);
/// 2. сегмент предпросмотра от последней точки черновика к `cursor_point` с
///    пониженной альфой `PREVIEW_ALPHA` (только для непустого черновика);
/// 3. пустые квадратики вершин всех сохранённых линий и черновика в цвете
///    соответствующей линии (фиксированная экранная сторона ~5 px).
pub fn overlay_vertices(
    lines: &[StructuralLine],
    draft: Option<&StructuralLineDraft>,
    cursor_point: Option<Vec2>,
    camera: &Camera,
    viewport: (u32, u32),
) -> Vec<LineVertex> {
    overlay_vertices_with_selection(lines, draft, cursor_point, None, None, camera, viewport)
}

/// То же, что [`overlay_vertices`], плюс подсветка выделенной линии: сегменты
/// остаются в цвете `line.color`, её квадратики получают цвет и размер подсветки,
/// а выбранная вершина — свой контрастный цвет и больший квадратик (рисуется
/// последней, поверх остальных). При `continuation_from_start` (без черновика)
/// добавляется сегмент предпросмотра от активного конца выделенной линии к
/// `cursor_point` с альфой `PREVIEW_ALPHA`.
pub fn overlay_vertices_with_selection(
    lines: &[StructuralLine],
    draft: Option<&StructuralLineDraft>,
    cursor_point: Option<Vec2>,
    continuation_from_start: Option<bool>,
    selection: Option<StructuralLineHighlight>,
    camera: &Camera,
    viewport: (u32, u32),
) -> Vec<LineVertex> {
    let selected_index = match (selection, draft) {
        (Some(sel), None) if sel.line < lines.len() => Some(sel.line),
        _ => None,
    };
    let mut out = Vec::new();
    for line in lines {
        let segments = segments_between(&line.points);
        out.extend(baseline::overlay_vertices_styled(
            &segments,
            &[],
            camera,
            viewport,
            line.color,
            SQUARE_SIDE_PX,
        ));
    }
    if draft.is_none()
        && let (Some(from_start), Some(sel_index), Some(cursor)) =
            (continuation_from_start, selected_index, cursor_point)
        && cursor.is_finite()
    {
        let line = &lines[sel_index];
        let anchor = if from_start {
            line.points.first().copied()
        } else {
            line.points.last().copied()
        };
        if let Some(anchor) = anchor
            && (cursor - anchor).length() > 1e-6
        {
            let color = line.color.extend(PREVIEW_ALPHA);
            out.push(LineVertex::new(anchor.extend(SURFACE_Z), color));
            out.push(LineVertex::new(cursor.extend(SURFACE_Z), color));
        }
    }
    if let Some(draft) = draft {
        let segments = segments_between(draft.points());
        out.extend(baseline::overlay_vertices_styled(
            &segments,
            &[],
            camera,
            viewport,
            draft.color(),
            SQUARE_SIDE_PX,
        ));
        if let (Some(&last), Some(cursor)) = (draft.points().last(), cursor_point)
            && cursor.is_finite()
            && (cursor - last).length() > 1e-6
        {
            let color = draft.color().extend(PREVIEW_ALPHA);
            out.push(LineVertex::new(last.extend(SURFACE_Z), color));
            out.push(LineVertex::new(cursor.extend(SURFACE_Z), color));
        }
    }
    for (index, line) in lines.iter().enumerate() {
        if Some(index) == selected_index {
            continue;
        }
        out.extend(baseline::overlay_vertices_styled(
            &[],
            &line.points,
            camera,
            viewport,
            line.color,
            SQUARE_SIDE_PX,
        ));
    }
    if let Some(draft) = draft {
        out.extend(baseline::overlay_vertices_styled(
            &[],
            draft.points(),
            camera,
            viewport,
            draft.color(),
            SQUARE_SIDE_PX,
        ));
    }
    if let Some(sel_index) = selected_index {
        let line = &lines[sel_index];
        let vertex = selection.and_then(|sel| sel.vertex).filter(|&v| v < line.points.len());
        let other_points: Vec<Vec2> = line
            .points
            .iter()
            .enumerate()
            .filter_map(|(i, &p)| (Some(i) != vertex).then_some(p))
            .collect();
        out.extend(baseline::overlay_vertices_styled(
            &[],
            &other_points,
            camera,
            viewport,
            SELECTION_SQUARE_COLOR,
            SELECTED_SQUARE_SIDE_PX,
        ));
        if let Some(v) = vertex {
            out.extend(baseline::overlay_vertices_styled(
                &[],
                &[line.points[v]],
                camera,
                viewport,
                SELECTED_VERTEX_COLOR,
                SELECTED_VERTEX_SIDE_PX,
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    const VIEWPORT: (u32, u32) = (1280, 720);

    fn top_down_camera(height: f32) -> Camera {
        // Не строго вертикальный взгляд: при look_at с up = Z камера ровно над
        // целью вырождена; слегка наклоняем взгляд вперёд по +Y.
        Camera::new(Vec3::new(0.0, -height * 0.5, height), Vec3::ZERO)
    }

    /// Мировая точка на `SURFACE_Z` под экранной позицией курсора.
    fn ground_at_screen(camera: &Camera, sx: f32, sy: f32) -> Vec2 {
        let aspect = VIEWPORT.0 as f32 / VIEWPORT.1 as f32;
        let ray = camera.screen_to_ray(aspect, VIEWPORT.0 as f32, VIEWPORT.1 as f32, sx, sy);
        let t = ray.horizontal_plane_intersection(SURFACE_Z).unwrap();
        ray.at(t).truncate()
    }

    #[test]
    fn draft_point_threshold_is_ten_pixels_independent_of_zoom() {
        for height in [300.0, 3000.0] {
            let camera = top_down_camera(height);
            let center_screen = (VIEWPORT.0 as f32 * 0.5, VIEWPORT.1 as f32 * 0.5);
            let a = ground_at_screen(&camera, center_screen.0, center_screen.1);
            let near = ground_at_screen(&camera, center_screen.0 + 9.5, center_screen.1);
            let exact = ground_at_screen(&camera, center_screen.0 + 10.0, center_screen.1);
            let far = ground_at_screen(&camera, center_screen.0 + 40.0, center_screen.1);

            let mut draft = StructuralLineDraft::new();
            assert!(draft.add_point(a, None), "первая точка ставится без порога");

            let near_d = screen_distance_px(&camera, VIEWPORT, a, (center_screen.0 + 9.5, center_screen.1)).unwrap();
            assert!(near_d < MIN_POINT_DISTANCE_PX && near_d > 9.0);
            assert!(!draft.add_point(near, Some(near_d)), "ближе 10 px не ставится");

            let exact_d = screen_distance_px(&camera, VIEWPORT, a, (center_screen.0 + 10.0, center_screen.1)).unwrap();
            assert!((exact_d - 10.0).abs() < 0.01, "экранная дистанция: {exact_d}");
            assert!(draft.add_point(exact, Some(exact_d)), "ровно 10 px ставится");

            assert!(!draft.add_point(far, None), "без известной экранной дистанции вторая точка не ставится");
            let far_d = screen_distance_px(&camera, VIEWPORT, a, (center_screen.0 + 40.0, center_screen.1)).unwrap();
            assert!(draft.add_point(far, Some(far_d)), "дальше 10 px ставится");
            assert_eq!(draft.point_count(), 3);
        }
    }

    #[test]
    fn add_point_ignores_non_finite_and_zero_viewport_is_safe() {
        let camera = top_down_camera(500.0);
        assert_eq!(screen_distance_px(&camera, (0, 720), Vec2::ZERO, (0.0, 0.0)), None);
        let mut draft = StructuralLineDraft::new();
        assert!(!draft.add_point(Vec2::new(f32::NAN, 0.0), None));
        assert!(!draft.add_point(Vec2::new(f32::INFINITY, 1.0), None));
        assert_eq!(draft.point_count(), 0);
    }

    #[test]
    fn pop_point_removes_down_to_zero_and_drawing_continues() {
        let mut draft = StructuralLineDraft::new();
        assert!(!draft.pop_point());
        assert!(draft.add_point(Vec2::new(0.0, 0.0), None));
        assert!(draft.add_point(Vec2::new(100.0, 0.0), Some(30.0)));
        assert!(draft.add_point(Vec2::new(200.0, 50.0), Some(30.0)));
        assert_eq!(draft.point_count(), 3);

        assert!(draft.pop_point());
        assert!(draft.pop_point());
        assert!(draft.pop_point());
        assert!(!draft.pop_point());
        assert_eq!(draft.point_count(), 0);
        assert!(!draft.can_finish());
        assert!(draft.to_line().is_none());

        // Продолжение рисования после нуля: точки ставятся снова.
        assert!(draft.add_point(Vec2::new(-50.0, -50.0), None));
        assert!(draft.add_point(Vec2::new(50.0, 50.0), Some(25.0)));
        assert_eq!(draft.points(), [Vec2::new(-50.0, -50.0), Vec2::new(50.0, 50.0)]);
    }

    #[test]
    fn can_finish_requires_two_points_and_preserves_color_and_coords() {
        let mut draft = StructuralLineDraft::new();
        assert!(!draft.can_finish());
        assert_eq!(draft.color(), DEFAULT_STRUCTURAL_LINE_COLOR);
        assert!(draft.add_point(Vec2::new(12.5, -40.25), None));
        assert!(!draft.can_finish());
        assert!(draft.to_line().is_none());

        let color = color_from_hex("#ff8800").unwrap();
        draft.set_color(color);
        draft.set_color(Vec3::new(f32::NAN, 0.0, 0.0));
        assert_eq!(draft.color(), color, "неконечный цвет не меняет выбранный");
        assert!(draft.add_point(Vec2::new(-300.0, 700.0), Some(120.0)));
        assert!(draft.can_finish());
        let line = draft.to_line().expect("линия собирается из 2 точек");
        assert_eq!(
            line.points,
            vec![Vec2::new(12.5, -40.25), Vec2::new(-300.0, 700.0)]
        );
        assert_eq!(line.color, color);
    }

    #[test]
    fn hex_color_roundtrip_and_validation() {
        assert_eq!(color_to_hex(DEFAULT_STRUCTURAL_LINE_COLOR), "#00e5b0");
        assert_eq!(color_from_hex("#00e5b0"), Some(DEFAULT_STRUCTURAL_LINE_COLOR));
        assert_eq!(color_from_hex("00E5B0"), Some(DEFAULT_STRUCTURAL_LINE_COLOR));
        assert_eq!(color_from_hex("#ffffff"), Some(Vec3::ONE));
        assert_eq!(color_from_hex("#000000"), Some(Vec3::ZERO));
        assert_eq!(color_from_hex("#12abEF").map(color_to_hex), Some("#12abef".to_owned()));
        for bad in ["", "#12345", "#1234567", "#gg0000", "red", "#12 456"] {
            assert_eq!(color_from_hex(bad), None, "принят неверный цвет: {bad}");
        }
        assert_eq!(color_to_hex(Vec3::new(-1.0, 2.0, 0.5)), "#00ff80");
    }

    #[test]
    fn overlay_has_z0_ordered_segments_preview_and_squares() {
        let camera = top_down_camera(2000.0);
        let red = Vec3::new(1.0, 0.0, 0.0);
        let line1 = StructuralLine {
            points: vec![Vec2::new(-300.0, 0.0), Vec2::new(0.0, 100.0), Vec2::new(300.0, 0.0)],
            color: red,
        };
        let mut draft = StructuralLineDraft::new();
        let blue = Vec3::new(0.0, 0.2, 1.0);
        draft.set_color(blue);
        assert!(draft.add_point(Vec2::new(-100.0, -200.0), None));
        assert!(draft.add_point(Vec2::new(150.0, -250.0), Some(50.0)));
        let cursor = Some(Vec2::new(400.0, -100.0));

        // Без черновика предпросмотра нет: 2 сегмента (4 вершины) + 3 квадратика (24 вершины).
        let only_saved = overlay_vertices(std::slice::from_ref(&line1), None, cursor, &camera, VIEWPORT);
        assert_eq!(only_saved.len(), 4 + 3 * 8);
        assert!(only_saved.iter().all(|v| v.position[2] == SURFACE_Z && (v.color[3] - 1.0).abs() < 1e-6));
        assert_eq!(Vec2::from([only_saved[0].position[0], only_saved[0].position[1]]), line1.points[0]);
        assert_eq!(Vec2::from([only_saved[3].position[0], only_saved[3].position[1]]), line1.points[2]);

        let draft_only = overlay_vertices(&[], Some(&draft), cursor, &camera, VIEWPORT);
        // Сегмент черновика (2) + предпросмотр (2) + 2 квадратика (16).
        assert_eq!(draft_only.len(), 4 + 2 * 8);
        assert!(draft_only.iter().all(|v| v.position[2] == SURFACE_Z));
        // Сегмент черновика непрозрачный и в его цвете.
        assert!((draft_only[0].color[3] - 1.0).abs() < 1e-6);
        assert!((draft_only[0].color[0] - blue.x).abs() < 1e-6);
        // Предпросмотр идёт от последней точки к курсору с пониженной альфой.
        let p0 = Vec2::new(draft_only[2].position[0], draft_only[2].position[1]);
        let p1 = Vec2::new(draft_only[3].position[0], draft_only[3].position[1]);
        assert!((p0 - Vec2::new(150.0, -250.0)).length() < 1e-3, "начало предпросмотра: {p0:?}");
        assert!((p1 - Vec2::new(400.0, -100.0)).length() < 1e-3, "конец предпросмотра: {p1:?}");
        assert!(draft_only[2].color[3] < 1.0 && draft_only[2].color[3] > 0.0);
        // Квадратики черновика в цвете черновика.
        assert!((draft_only[4].color[0] - blue.x).abs() < 1e-6);

        let both = overlay_vertices(&[line1], Some(&draft), cursor, &camera, VIEWPORT);
        assert_eq!(both.len(), (4 + 2 + 2) + (3 + 2) * 8);

        // Предпросмотр исчезает, если курсора нет (или совпадает с последней точкой).
        let no_cursor = overlay_vertices(&[], Some(&draft), None, &camera, VIEWPORT);
        assert_eq!(no_cursor.len(), 2 + 2 * 8);
        let same_cursor = overlay_vertices(&[], Some(&draft), Some(Vec2::new(150.0, -250.0)), &camera, VIEWPORT);
        assert_eq!(same_cursor.len(), 2 + 2 * 8);

        assert!(overlay_vertices(&[], None, None, &camera, VIEWPORT).is_empty());
        assert!(overlay_vertices(&[], None, None, &camera, (0, 0)).is_empty());
    }

    #[test]
    fn vertex_squares_keep_constant_screen_size_at_different_zoom() {
        for height in [200.0, 5000.0] {
            let camera = top_down_camera(height);
            let center = Vec2::new(120.0, -80.0);
            let vertices = overlay_vertices(&[], None, None, &camera, VIEWPORT);
            let squares = overlay_vertices(
                &[StructuralLine { points: vec![center, center + Vec2::new(200.0, 0.0)], color: Vec3::ONE }],
                None,
                None,
                &camera,
                VIEWPORT,
            );
            assert!(vertices.is_empty());
            // Два квадратика: первый начинается с индекса 4 (2 сегмента? нет: 1 сегмент = 2 вершины).
            let first_square = &squares[2..10];
            let aspect = VIEWPORT.0 as f32 / VIEWPORT.1 as f32;
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for v in first_square {
                let (sx, sy) = camera.world_to_screen(aspect, VIEWPORT.0 as f32, VIEWPORT.1 as f32, Vec3::from_array(v.position)).unwrap();
                min_x = min_x.min(sx);
                max_x = max_x.max(sx);
                min_y = min_y.min(sy);
                max_y = max_y.max(sy);
            }
            assert!(((max_x - min_x) - SQUARE_SIDE_PX).abs() < 0.05, "ширина квадратика {} px при высоте {height}", max_x - min_x);
            assert!(((max_y - min_y) - SQUARE_SIDE_PX).abs() < 0.05, "высота квадратика {} px при высоте {height}", max_y - min_y);
        }
    }

    fn screen_of(camera: &Camera, world: Vec2) -> (f32, f32) {
        let aspect = VIEWPORT.0 as f32 / VIEWPORT.1 as f32;
        camera
            .world_to_screen(aspect, VIEWPORT.0 as f32, VIEWPORT.1 as f32, world.extend(SURFACE_Z))
            .expect("точка перед камерой")
    }

    fn square_screen_width(camera: &Camera, verts: &[LineVertex]) -> f32 {
        let aspect = VIEWPORT.0 as f32 / VIEWPORT.1 as f32;
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        for v in verts {
            let p = Vec3::from_array(v.position);
            let (sx, _) = camera.world_to_screen(aspect, VIEWPORT.0 as f32, VIEWPORT.1 as f32, p).unwrap();
            min_x = min_x.min(sx);
            max_x = max_x.max(sx);
        }
        max_x - min_x
    }

    #[test]
    fn segment_distance_handles_interior_endpoints_and_degenerate_segment() {
        assert!((screen_point_segment_distance((5.0, 3.0), (0.0, 0.0), (10.0, 0.0)) - 3.0).abs() < 1e-5);
        assert!((screen_point_segment_distance((-4.0, 0.0), (0.0, 0.0), (10.0, 0.0)) - 4.0).abs() < 1e-5);
        assert!((screen_point_segment_distance((14.0, 3.0), (0.0, 0.0), (10.0, 0.0)) - 5.0).abs() < 1e-5);
        assert!((screen_point_segment_distance((3.0, 4.0), (0.0, 0.0), (0.0, 0.0)) - 5.0).abs() < 1e-5);
    }

    #[test]
    fn pick_line_prioritizes_vertices_and_respects_pixel_thresholds_at_zooms() {
        for height in [200.0, 3000.0] {
            let camera = top_down_camera(height);
            let line = StructuralLine {
                points: vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)],
                color: Vec3::ONE,
            };
            let s0 = screen_of(&camera, line.points[0]);
            let s1 = screen_of(&camera, line.points[1]);

            let near_edge_of_box = (s0.0 + 5.5, s0.1 - 5.5);
            assert_eq!(
                pick_structural_line(std::slice::from_ref(&line), &camera, VIEWPORT, near_edge_of_box),
                Some(StructuralLineHit::Vertex { line: 0, point: 0 }),
                "внутри зоны 12×12 вершина имеет приоритет над сегментом при высоте {height}"
            );

            let outside_box = (s0.0 + 6.5, s0.1 + 40.0);
            assert_eq!(
                pick_structural_line(std::slice::from_ref(&line), &camera, VIEWPORT, outside_box),
                None,
                "за пределами зоны 6 px и далеко от сегмента попадания нет (высота {height})"
            );

            // Середина сегмента со смещением по перпендикуляру в экранных пикселях.
            let dx = s1.0 - s0.0;
            let dy = s1.1 - s0.1;
            let len = dx.hypot(dy);
            let normal = (-dy / len, dx / len);
            let mid = ((s0.0 + s1.0) * 0.5, (s0.1 + s1.1) * 0.5);
            for (offset, expected_hit) in [
                (0.0, true),
                (5.5, true),
                (6.0, true),
                (6.5, false),
                (20.0, false),
            ] {
                let cursor = (mid.0 + normal.0 * offset, mid.1 + normal.1 * offset);
                assert_eq!(
                    pick_structural_line(std::slice::from_ref(&line), &camera, VIEWPORT, cursor).is_some(),
                    expected_hit,
                    "попадание в сегмент при смещении {offset} px (высота {height})"
                );
            }
            assert!(pick_structural_line(&[], &camera, VIEWPORT, mid).is_none());
            assert!(pick_structural_line(std::slice::from_ref(&line), &camera, (0, 0), mid).is_none());
        }
    }

    #[test]
    fn pick_line_picks_closest_line_and_prefers_any_hit_vertex_over_segments() {
        let camera = top_down_camera(1500.0);
        let s_base = screen_of(&camera, Vec2::ZERO);
        // Две параллельные на экране линии: переводим экранные точки в мировые на Z=0.
        let world_from_screen = |sx: f32, sy: f32| ground_at_screen(&camera, sx, sy);
        let line_a = StructuralLine {
            points: vec![world_from_screen(s_base.0 - 100.0, s_base.1), world_from_screen(s_base.0 + 100.0, s_base.1)],
            color: Vec3::ONE,
        };
        let line_b = StructuralLine {
            points: vec![world_from_screen(s_base.0 - 100.0, s_base.1 + 12.0), world_from_screen(s_base.0 + 100.0, s_base.1 + 12.0)],
            color: Vec3::ONE,
        };
        let lines = vec![line_a, line_b];

        // Ближе к первой (3 px от A, 9 px от B).
        assert_eq!(
            pick_structural_line(&lines, &camera, VIEWPORT, (s_base.0, s_base.1 + 3.0)),
            Some(StructuralLineHit::Segment { line: 0, segment: 0 })
        );
        // Ближе ко второй.
        assert_eq!(
            pick_structural_line(&lines, &camera, VIEWPORT, (s_base.0, s_base.1 + 8.0)),
            Some(StructuralLineHit::Segment { line: 1, segment: 0 })
        );

        // Вершина второй линии в зоне захвата побеждает сегмент первой, даже если курсор рядом с сегментом A.
        let vertex_b_screen = screen_of(&camera, lines[1].points[0]);
        let near_vertex_b_far_box_a = (vertex_b_screen.0 + 4.0, vertex_b_screen.1);
        let hit = pick_structural_line(&lines, &camera, VIEWPORT, near_vertex_b_far_box_a);
        assert_eq!(hit, Some(StructuralLineHit::Vertex { line: 1, point: 0 }));

        // Пересечение двух линий: вершина одной линии важнее чужого сегмента.
        let crossing_a = StructuralLine {
            points: vec![world_from_screen(s_base.0 - 50.0, s_base.1), world_from_screen(s_base.0 + 50.0, s_base.1)],
            color: Vec3::ONE,
        };
        let crossing_b = StructuralLine {
            points: vec![world_from_screen(s_base.0, s_base.1 - 50.0), world_from_screen(s_base.0, s_base.1 + 50.0)],
            color: Vec3::ONE,
        };
        assert_eq!(
            pick_structural_line(&[crossing_a, crossing_b], &camera, VIEWPORT, s_base),
            Some(StructuralLineHit::Segment { line: 0, segment: 0 }),
            "на пересечении без вершин берётся первая равнодалёкая линия"
        );
    }

    #[test]
    fn overlay_selection_keeps_segment_color_and_highlights_squares_fixed_px() {
        for height in [250.0, 4000.0] {
            let camera = top_down_camera(height);
            let teal = Vec3::new(0.0, 0.9, 0.7);
            let magenta = Vec3::new(1.0, 0.0, 1.0);
            let line0 = StructuralLine {
                points: vec![Vec2::new(-300.0, 0.0), Vec2::new(0.0, 100.0)],
                color: teal,
            };
            let line1 = StructuralLine {
                points: vec![Vec2::new(-200.0, 200.0), Vec2::new(0.0, 250.0), Vec2::new(200.0, 200.0)],
                color: magenta,
            };
            let lines = vec![line0, line1];
            let highlight = StructuralLineHighlight { line: 1, vertex: Some(1) };
            let out = overlay_vertices_with_selection(&lines, None, Some(Vec2::new(999.0, 999.0)), None, Some(highlight), &camera, VIEWPORT);
            // Сегменты: line0 2 вершины + line1 4 вершины = 6.
            // Квадратики line0: 16. Два обычных квадратика выделенной: 16. Один выбранный: 8. Итого 46.
            assert_eq!(out.len(), 46, "число вершин оверлея (высота {height})");
            assert!(out.iter().all(|v| v.position[2] == SURFACE_Z && (v.color[3] - 1.0).abs() < 1e-6));
            assert!(out[..6].iter().all(|v| (v.color[0] - magenta.x).abs() < 1e-5 || (v.color[0] - teal.x).abs() < 1e-5));
            assert!((out[0].color[0] - teal.x).abs() < 1e-5);
            assert!((out[2].color[0] - magenta.x).abs() < 1e-5, "сегмент выбранной линии сохраняет её цвет, а не цвет подсветки");

            // Квадратики невыделенной line0 — в её цвете (индексы 6..22).
            assert!(out[6..22].iter().all(|v| (v.color[0] - teal.x).abs() < 1e-5 && (v.color[1] - teal.y).abs() < 1e-5));
            // Два остальных квадратика выбранной линии — оранжевые, 7 px (индексы 22..38).
            assert!(out[22..38].iter().all(|v| (v.color[0] - SELECTION_SQUARE_COLOR.x).abs() < 1e-5));
            let w_sel = square_screen_width(&camera, &out[22..30]);
            assert!((w_sel - SELECTED_SQUARE_SIDE_PX).abs() < 0.05, "ширина квадратика подсветки {w_sel}");
            // Выбранная вершина — последние 8 вершин, красные, 9 px.
            assert!(out[38..46].iter().all(|v| (v.color[0] - SELECTED_VERTEX_COLOR.x).abs() < 1e-5 && v.color[1] < 0.2));
            let w_vertex = square_screen_width(&camera, &out[38..46]);
            assert!((w_vertex - SELECTED_VERTEX_SIDE_PX).abs() < 0.05, "ширина квадратика выбранной вершины {w_vertex}");

            // Центр квадратика выбранной вершины в экранных пикселях совпадает с проекцией points[1].
            let aspect = VIEWPORT.0 as f32 / VIEWPORT.1 as f32;
            let (expected_sx, expected_sy) = screen_of(&camera, lines[1].points[1]);
            let (mut min_sx, mut max_sx, mut min_sy, mut max_sy) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
            for v in &out[38..46] {
                let (sx, sy) = camera.world_to_screen(aspect, VIEWPORT.0 as f32, VIEWPORT.1 as f32, Vec3::from_array(v.position)).unwrap();
                min_sx = min_sx.min(sx);
                max_sx = max_sx.max(sx);
                min_sy = min_sy.min(sy);
                max_sy = max_sy.max(sy);
            }
            assert!((((min_sx + max_sx) * 0.5 - expected_sx).abs() < 0.25) && (((min_sy + max_sy) * 0.5 - expected_sy).abs() < 0.25), "экранный центр квадратика: dx={} dy={} (height={height})", (min_sx + max_sx) * 0.5 - expected_sx, (min_sy + max_sy) * 0.5 - expected_sy);

            // Без выбранной вершины все 3 квадратика линии — цвета подсветки 7 px, всего тоже 46 вершин.
            let no_vertex = overlay_vertices_with_selection(
                &lines,
                None,
                None,
                None,
                Some(StructuralLineHighlight { line: 1, vertex: None }),
                &camera,
                VIEWPORT,
            );
            assert_eq!(no_vertex.len(), 46);
            assert!(no_vertex[22..46].iter().all(|v| (v.color[0] - SELECTION_SQUARE_COLOR.x).abs() < 1e-5));
            assert!((square_screen_width(&camera, &no_vertex[38..46]) - SELECTED_SQUARE_SIDE_PX).abs() < 0.05);

            // Некорректный индекс выделения игнорируется — совпадает с обычным оверлеем.
            let invalid = overlay_vertices_with_selection(
                &lines,
                None,
                None,
                None,
                Some(StructuralLineHighlight { line: 7, vertex: None }),
                &camera,
                VIEWPORT,
            );
            assert_eq!(invalid, overlay_vertices(&lines, None, None, &camera, VIEWPORT));
        }
    }

    #[test]
    fn continuation_session_tracks_active_end_and_protects_original_points() {
        let original = vec![Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0)];
        for from_start in [false, true] {
            let session = StructuralLineContinuation::new(from_start, original.len());
            let mut points = original.clone();
            assert_eq!(session.active_end(&points), Some(if from_start { original[0] } else { original[1] }));
            assert_eq!(session.added_count(points.len()), 0);
            assert!(!session.remove_last_added(&mut points), "исходные точки Backspace не удаляет");

            let added_a = if from_start { Vec2::new(-50.0, 20.0) } else { Vec2::new(150.0, 20.0) };
            let added_b = if from_start { Vec2::new(-90.0, 40.0) } else { Vec2::new(200.0, 40.0) };
            session.insert_point(&mut points, added_a);
            session.insert_point(&mut points, added_b);
            assert_eq!(session.added_count(points.len()), 2);
            if from_start {
                assert_eq!(&points[..2], &[added_b, added_a]);
            } else {
                assert_eq!(&points[2..], &[added_a, added_b]);
            }

            assert!(session.remove_last_added(&mut points));
            assert_eq!(points.len(), 3);
            assert!(session.remove_last_added(&mut points));
            assert_eq!(points, original, "обе добавленные точки удалены, исходные на месте");
            assert!(!session.remove_last_added(&mut points));
        }
    }

    #[test]
    fn insert_action_prefers_end_zones_and_inserts_on_segment_with_min_distance() {
        for height in [200.0, 3000.0] {
            let camera = top_down_camera(height);
            let line = StructuralLine {
                points: vec![
                    ground_at_screen(&camera, 400.0, 360.0),
                    ground_at_screen(&camera, 800.0, 360.0),
                    ground_at_screen(&camera, 800.0, 560.0),
                ],
                color: Vec3::ONE,
            };
            let p0 = screen_of(&camera, line.points[0]);
            let p1 = screen_of(&camera, line.points[1]);
            let p2 = screen_of(&camera, line.points[2]);

            // В зоне первой/последней вершины (12×12 px) — продолжение.
            assert_eq!(
                insert_action_for_line(&line.points, &camera, VIEWPORT, (p0.0 + 5.5, p0.1), None),
                Some(InsertKeyAction::StartContinuation { from_start: true })
            );
            assert_eq!(
                insert_action_for_line(&line.points, &camera, VIEWPORT, (p2.0 - 5.5, p2.1 + 5.5), None),
                Some(InsertKeyAction::StartContinuation { from_start: false })
            );

            // В середине сегмента 0 с небольшим смещением (<6 px): точка ложится на отрезок AB.
            let mid = (p0.0 + 200.0, p0.1 + 3.0);
            let ground = ground_at_screen(&camera, mid.0, mid.1);
            let action = insert_action_for_line(&line.points, &camera, VIEWPORT, mid, Some(ground));
            let Some(InsertKeyAction::InsertVertex { segment, point }) = action else {
                panic!("ожидалась вставка в сегмент, получено {action:?}");
            };
            assert_eq!(segment, 0);
            let ab = line.points[1] - line.points[0];
            let t = (point - line.points[0]).dot(ab) / ab.length_squared();
            assert!(t > 0.1 && t < 0.9 && (point - (line.points[0] + ab * t)).length() < 1e-3, "точка на отрезке");

            // Далеко от линии — None.
            assert_eq!(insert_action_for_line(&line.points, &camera, VIEWPORT, (200.0, 100.0), Some(Vec2::ZERO)), None);

            // Близко к концу отрезка (< 10 px на экране от конца проекции) — защита от нулевых звеньев.
            let near_end_cursor = (p1.0 - 8.0, p1.1 + 2.0);
            let near_end_ground = ground_at_screen(&camera, near_end_cursor.0, near_end_cursor.1);
            assert_eq!(
                insert_action_for_line(&line.points, &camera, VIEWPORT, near_end_cursor, Some(near_end_ground)),
                None,
                "ближе 10 px к концу отрезка вставка не делается (высота {height})"
            );
        }
    }

    #[test]
    fn insert_action_closest_end_wins_when_zones_overlap() {
        let camera = top_down_camera(500.0);
        // Соседние точки на экране в пределах 12 px: зоны 12×12 пересекаются.
        let s_a = (600.0, 360.0);
        let s_b = (608.0, 360.0);
        let points = vec![
            ground_at_screen(&camera, s_a.0, s_a.1),
            ground_at_screen(&camera, 900.0, 500.0),
            ground_at_screen(&camera, s_b.0, s_b.1),
        ];
        assert_eq!(
            insert_action_for_line(&points, &camera, VIEWPORT, (606.0, 360.0), None),
            Some(InsertKeyAction::StartContinuation { from_start: false }),
            "курсор ближе ко второй точке — продолжение от последней"
        );
        assert_eq!(
            insert_action_for_line(&points, &camera, VIEWPORT, (602.0, 360.0), None),
            Some(InsertKeyAction::StartContinuation { from_start: true })
        );
    }

    #[test]
    fn continuation_overlay_draws_preview_from_active_end_with_preview_alpha() {
        let camera = top_down_camera(1500.0);
        let teal = Vec3::new(0.0, 0.9, 0.7);
        let line = StructuralLine {
            points: vec![Vec2::new(-200.0, 0.0), Vec2::new(200.0, 0.0), Vec2::new(300.0, 100.0)],
            color: teal,
        };
        let cursor = Vec2::new(450.0, 200.0);
        let selection = Some(StructuralLineHighlight { line: 0, vertex: None });
        for from_start in [false, true] {
            let out = overlay_vertices_with_selection(
                std::slice::from_ref(&line),
                None,
                Some(cursor),
                Some(from_start),
                selection,
                &camera,
                VIEWPORT,
            );
            // 2 сегмента линии (4) + предпросмотр (2) + 3 квадратика подсветки (24) = 30.
            assert_eq!(out.len(), 30);
            assert!((out[4].color[3] - PREVIEW_ALPHA).abs() < 1e-6);
            assert!((out[4].color[0] - teal.x).abs() < 1e-5);
            let start = Vec2::new(out[4].position[0], out[4].position[1]);
            let end = Vec2::new(out[5].position[0], out[5].position[1]);
            let expected_anchor = if from_start { line.points[0] } else { line.points[2] };
            assert!((start - expected_anchor).length() < 1e-3, "начало резинки: {start:?}");
            assert!((end - cursor).length() < 1e-3, "конец резинки: {end:?}");
            assert!(out.iter().all(|v| v.position[2] == SURFACE_Z));
        }
    }
}
