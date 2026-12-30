//! Базисная линия растра и режим её интерактивной постановки на сцене.
//!
//! Линия задаётся двумя точками на картинке растра: в `RasterLayer` они хранятся
//! в долях полуразмера слоя (`rel` в `[-1, 1]`, где `(-1, -1)` — нижний левый угол
//! квада, `(1, 1)` — верхний правый). Поэтому точки жёстко привязаны к картинке:
//! перенос, поворот и изменение размера слоя двигают, поворачивают и масштабируют
//! линию вместе с ним без пересчёта самих точек в документе.
//!
//! Модуль не зависит от окна и GPU: `App` переводит курсор в точку плоскости
//! `Z = 0` и экранные пиксели, вызывает методы этого модуля, а затем рисует
//! возвращённые вершины оверлея.

use glam::{Vec2, Vec3};
use serde::Serialize;

use crate::camera::Camera;
use crate::mesh::LineVertex;
use crate::scene::{RasterLayer, SURFACE_Z};

/// Сторона пустого квадратика точки на экране в физических пикселях
/// (не зависит от зума камеры).
pub const SQUARE_SIDE_PX: f32 = 5.0;

/// Половина стороны квадратной зоны захвата квадратика на экране: 6 пикселей
/// в каждую сторону от центра (зона 12 × 12 пикселей при квадратике 5 × 5).
pub const HIT_HALF_SIZE_PX: f32 = 6.0;

/// Минимальная длина базисной линии в экранных пикселях: ближе этого порога
/// вторая точка не ставится, чтобы линия не вырождалась в ноль.
pub const MIN_LINE_LENGTH_PX: f32 = 20.0;

/// Цвет базисной линии и её квадратиков — яркий голубой, отличный от красной
/// рамки выделения слоя.
pub const BASELINE_COLOR: Vec3 = Vec3::new(0.15, 0.85, 1.0);

/// Этап постановки линии, видимый панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BaselineStage {
    /// Ждём клик по растру для первой точки A.
    PointA,
    /// Точка A поставлена: можно таскать её квадратик или кликом вне его зоны
    /// захвата поставить вторую точку B.
    PointB,
}

/// Построенная базисная линия слоя: координаты `rel` в долях полуразмера слоя.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Baseline {
    pub a: Vec2,
    pub b: Vec2,
}

impl Baseline {
    /// Строит линию из мировых точек плоскости XY, если они конечны и их
    /// расстояние не меньше `min_length` (в метрах).
    pub fn from_world(
        layer: &RasterLayer,
        a_world: Vec2,
        b_world: Vec2,
        min_length: f32,
    ) -> Option<Self> {
        if !a_world.is_finite() || !b_world.is_finite() {
            return None;
        }
        if (b_world - a_world).length() < min_length {
            return None;
        }
        Some(Self {
            a: rel_from_world(layer, a_world),
            b: rel_from_world(layer, b_world),
        })
    }

    /// Мировые координаты точек A и B на текущем положении, размере и угле слоя.
    pub fn world_points(&self, layer: &RasterLayer) -> (Vec2, Vec2) {
        (world_from_rel(layer, self.a), world_from_rel(layer, self.b))
    }
}

/// Мировая точка XY из локальных долей полуразмера слоя (`rel`).
pub fn world_from_rel(layer: &RasterLayer, rel: Vec2) -> Vec2 {
    let local = rel * layer.half_size();
    let (sin, cos) = layer.rotation.sin_cos();
    layer.center() + Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos)
}

/// Обратное преобразование: локальные доли полуразмера слоя для мировой точки XY.
pub fn rel_from_world(layer: &RasterLayer, point: Vec2) -> Vec2 {
    let offset = point - layer.center();
    let (sin, cos) = layer.rotation.sin_cos();
    let local = Vec2::new(offset.x * cos + offset.y * sin, -offset.x * sin + offset.y * cos);
    let half = layer.half_size();
    Vec2::new(local.x / half.x.max(1e-6), local.y / half.y.max(1e-6))
}

/// Локальные доли точки плоскости, ограниченные прямоугольником картинки (`-1…1`).
fn clamped_rel_from_world(layer: &RasterLayer, point: Vec2) -> Vec2 {
    rel_from_world(layer, point).clamp(Vec2::splat(-1.0), Vec2::splat(1.0))
}

/// Параметры нажатия левой кнопки мыши для постановки линии.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacementPress {
    /// Экранная позиция курсора в физических пикселях.
    pub cursor_screen: (f32, f32),
    /// Точка плоскости `SURFACE_Z` под курсором в метрах.
    pub point_world: Vec2,
    /// Экранная позиция центра точки A, если она уже поставлена и спроецирована.
    pub a_screen: Option<(f32, f32)>,
    /// Половина стороны зоны захвата квадратика в пикселях.
    pub hit_half_px: f32,
    /// Минимальная длина линии в метрах на плоскости.
    pub min_length: f32,
}

/// Результат нажатия в режиме постановки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementResult {
    /// Линия достроена (вторая точка записана в слой), постановку можно закрыть.
    pub finished: bool,
    /// Позиция первой точки в черновике изменилась (постановка перешла к шагу B).
    pub changed: bool,
}

/// Активный режим постановки базисной линии одного слоя. До постановки второй
/// точки линия хранится как черновик `a_world` здесь, а исходная линия слоя
/// (если была) убрана в `backup` и возвращается при отмене через `Esc`/`cancel`.
pub struct BaselinePlacement {
    pub layer: usize,
    a_world: Option<Vec2>,
    drag_a: bool,
    drag_start_a: Option<Vec2>,
    backup: Option<Baseline>,
}

impl BaselinePlacement {
    /// Начинает постановку на слое: старая линия слоя временно убирается в
    /// резерв и восстанавливается при отмене.
    pub fn start(layer_index: usize, layer: &mut RasterLayer) -> Self {
        Self {
            layer: layer_index,
            a_world: None,
            drag_a: false,
            drag_start_a: None,
            backup: layer.baseline.take(),
        }
    }

    pub fn stage(&self) -> BaselineStage {
        if self.a_world.is_some() {
            BaselineStage::PointB
        } else {
            BaselineStage::PointA
        }
    }

    pub fn draft_a(&self) -> Option<Vec2> {
        self.a_world
    }

    pub fn is_dragging(&self) -> bool {
        self.drag_a
    }

    /// Обрабатывает нажатие левой кнопки мыши.
    /// Шаг A: клик по картинке ставит точку A и сразу позволяет её тянуть.
    /// Шаг B: нажатие внутри зоны захвата квадратика A начинает перетаскивание A;
    /// нажатие вне зоны захвата на картинке и на достаточном удалении ставит B.
    pub fn press(&mut self, input: PlacementPress, layer: &mut RasterLayer) -> PlacementResult {
        let Some(a) = self.a_world else {
            self.drag_a = false;
            self.drag_start_a = None;
            if !layer.contains_point(input.point_world) {
                return PlacementResult { finished: false, changed: false };
            }
            let placed = world_from_rel(layer, clamped_rel_from_world(layer, input.point_world));
            self.a_world = Some(placed);
            self.drag_a = true;
            self.drag_start_a = Some(placed);
            return PlacementResult { finished: false, changed: true };
        };

        let on_square = input.a_screen.is_some_and(|(sx, sy)| {
            (input.cursor_screen.0 - sx).abs() <= input.hit_half_px
                && (input.cursor_screen.1 - sy).abs() <= input.hit_half_px
        });
        if on_square {
            self.drag_a = true;
            self.drag_start_a = Some(a);
            return PlacementResult { finished: false, changed: false };
        }

        if !layer.contains_point(input.point_world) {
            return PlacementResult { finished: false, changed: false };
        }
        if let Some(baseline) = Baseline::from_world(layer, a, input.point_world, input.min_length) {
            layer.baseline = Some(baseline);
            self.backup = None;
            return PlacementResult { finished: true, changed: true };
        }
        PlacementResult { finished: false, changed: false }
    }

    /// Перемещение мыши во время перетаскивания квадратика A: точка следует за
    /// курсором, но не выходит за пределы картинки растра.
    pub fn update(&mut self, point_world: Option<Vec2>, layer: &RasterLayer) -> bool {
        if !self.drag_a {
            return false;
        }
        let Some(point) = point_world.filter(|p| p.is_finite()) else {
            return false;
        };
        let next = world_from_rel(layer, clamped_rel_from_world(layer, point));
        if self.a_world.is_none_or(|current| (next - current).length() > 1e-5) {
            self.a_world = Some(next);
            return true;
        }
        false
    }

    /// Отпускание кнопки мыши: перетаскивание фиксируется.
    pub fn end_drag(&mut self) {
        self.drag_a = false;
        self.drag_start_a = None;
    }

    /// Клавиша `Esc`: если точка A тащилась — откатывает только её положение к
    /// началу нажатия и возвращает `false` (постановка продолжается); иначе
    /// отменяет всю постановку с восстановлением исходной линии и возвращает `true`
    /// (вызывающий должен сбросить `Option<BaselinePlacement>`).
    pub fn escape(&mut self, layer: &mut RasterLayer) -> bool {
        if self.drag_a {
            if let (Some(start), Some(current)) = (self.drag_start_a, self.a_world)
                && (start - current).length() > 1e-5
            {
                self.a_world = Some(start);
            }
            self.end_drag();
            return false;
        }
        self.cancel(layer);
        true
    }

    /// Полная отмена постановки: слою возвращается исходная линия (или `None`).
    pub fn cancel(&mut self, layer: &mut RasterLayer) {
        layer.baseline = self.backup.take();
        self.a_world = None;
        self.end_drag();
    }

    /// Удаление слоя из документа: `false`, если удалён целевой слой (постановка
    /// должна быть закрыта без записи в слой); иначе корректирует индекс.
    pub fn adjust_after_removal(&mut self, removed_index: usize) -> bool {
        self.end_drag();
        if self.layer == removed_index {
            return false;
        }
        if self.layer > removed_index {
            self.layer -= 1;
        }
        true
    }

    /// Перестановка слоёв `a` и `b`: постановка остаётся на том же слое.
    pub fn adjust_after_swap(&mut self, a: usize, b: usize) {
        self.end_drag();
        if self.layer == a {
            self.layer = b;
        } else if self.layer == b {
            self.layer = a;
        }
    }
}

/// Вершины линии и пустых квадратиков для оверлея на плоскости `SURFACE_Z`.
/// `lines` — сегменты линий по мировым точкам XY, `squares` — мировые центры
/// квадратиков XY. Каждый квадратик строится через экранные координаты: его
/// углы сдвинуты ровно на `±SQUARE_SIDE_PX/2` пикселей от спроецированного центра
/// и обратно спроецированы на плоскость `SURFACE_Z`, поэтому на экране он всегда
/// имеет размер около `SQUARE_SIDE_PX` при любом зуме и наклоне камеры.
pub fn overlay_vertices(
    lines: &[(Vec2, Vec2)],
    squares: &[Vec2],
    camera: &Camera,
    viewport: (u32, u32),
) -> Vec<LineVertex> {
    overlay_vertices_styled(
        lines,
        squares,
        camera,
        viewport,
        BASELINE_COLOR,
        SQUARE_SIDE_PX,
    )
}

/// То же, что [`overlay_vertices`], но с заданным цветом линий/квадратиков и
/// стороной квадратика в экранных пикселях (используется маркерами группового
/// масштабирования, чтобы не смешиваться с голубыми базисными линиями).
pub fn overlay_vertices_styled(
    lines: &[(Vec2, Vec2)],
    squares: &[Vec2],
    camera: &Camera,
    viewport: (u32, u32),
    overlay_color: Vec3,
    square_side_px: f32,
) -> Vec<LineVertex> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let w = width as f32;
    let h = height as f32;
    let aspect = w / h;
    let color = overlay_color.extend(1.0);
    let mut out = Vec::with_capacity(lines.len() * 2 + squares.len() * 8);

    for &(a, b) in lines {
        if a.is_finite() && b.is_finite() {
            out.push(LineVertex::new(a.extend(SURFACE_Z), color));
            out.push(LineVertex::new(b.extend(SURFACE_Z), color));
        }
    }

    for &center in squares {
        if !center.is_finite() {
            continue;
        }
        let center3 = center.extend(SURFACE_Z);
        let Some((sx, sy)) = camera.world_to_screen(aspect, w, h, center3) else {
            continue;
        };
        let mut world_corners = Vec::with_capacity(4);
        for (dx, dy) in [
            (-0.5, -0.5),
            (0.5, -0.5),
            (0.5, 0.5),
            (-0.5, 0.5),
        ] {
            let ex = sx + dx * square_side_px;
            let ey = sy + dy * square_side_px;
            let ray = camera.screen_to_ray(aspect, w, h, ex, ey);
            let Some(t) = ray.horizontal_plane_intersection(SURFACE_Z) else {
                world_corners.clear();
                break;
            };
            let p = ray.at(t);
            world_corners.push(Vec3::new(p.x, p.y, SURFACE_Z));
        }
        if world_corners.len() != 4 {
            continue;
        }
        for index in 0..4 {
            out.push(LineVertex::new(world_corners[index], color));
            out.push(LineVertex::new(world_corners[(index + 1) % 4], color));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Rect;
    use std::path::Path;

    fn sample_layer() -> RasterLayer {
        let mut layer = RasterLayer::new("а".to_owned(), Path::new("a.png").to_path_buf(), 100, 50);
        layer.bounds = Rect::new(-50.0, -25.0, 50.0, 25.0);
        layer
    }

    fn press_at(
        cursor_screen: (f32, f32),
        point_world: Vec2,
        a_screen: Option<(f32, f32)>,
    ) -> PlacementPress {
        PlacementPress {
            cursor_screen,
            point_world,
            a_screen,
            hit_half_px: HIT_HALF_SIZE_PX,
            min_length: 10.0,
        }
    }

    #[test]
    fn rel_world_roundtrip_survives_translate_rotate_and_scale() {
        let mut layer = sample_layer();
        let a_world = Vec2::new(25.0, 10.0);
        let b_world = Vec2::new(-15.0, -8.0);
        let line = Baseline::from_world(&layer, a_world, b_world, 1.0).expect("линия корректна");
        assert!((rel_from_world(&layer, world_from_rel(&layer, Vec2::new(0.5, -0.5))) - Vec2::new(0.5, -0.5)).length() < 1e-5);

        layer.translate(120.0, -40.0);
        layer.rotation = 35f32.to_radians();
        layer.set_half_size(Vec2::new(100.0, 50.0));

        // Точки в долях полуразмера не изменились, а мировые позиции повернулись
        // и масштабировались вместе с квадом (привязка к UV картинки).
        let corners = layer.quad_corners();
        let (wa, wb) = line.world_points(&layer);
        let quad_point = |u: f32, v: f32| {
            let local = Vec2::new(u * layer.half_size().x, v * layer.half_size().y);
            let (sin, cos) = layer.rotation.sin_cos();
            layer.center() + Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos)
        };
        assert!((wa - quad_point(line.a.x, line.a.y)).length() < 1e-3);
        assert!((wb - quad_point(line.b.x, line.b.y)).length() < 1e-3);
        assert!(layer.contains_point(wa) && layer.contains_point(wb));
        assert!(corners.iter().all(|c| c.z == SURFACE_Z));
    }

    #[test]
    fn placement_places_a_drags_a_clamped_and_places_b_on_outside_click() {
        let mut layer = sample_layer();
        let mut placement = BaselinePlacement::start(0, &mut layer);
        assert_eq!(placement.stage(), BaselineStage::PointA);

        // Клик мимо растра на шаге A не ставит точку.
        let miss = placement.press(press_at((100.0, 100.0), Vec2::new(500.0, 0.0), None), &mut layer);
        assert_eq!(miss, PlacementResult { finished: false, changed: false });
        assert_eq!(placement.stage(), BaselineStage::PointA);

        // Клик по растру ставит A и сразу начинает перетаскивание квадратика.
        let placed = placement.press(press_at((640.0, 360.0), Vec2::new(-20.0, 5.0), None), &mut layer);
        assert_eq!(placed, PlacementResult { finished: false, changed: true });
        assert_eq!(placement.stage(), BaselineStage::PointB);
        assert!(placement.is_dragging());

        // Тащим курсор далеко за край — точка A не выходит за пределы картинки.
        assert!(placement.update(Some(Vec2::new(500.0, 500.0)), &layer));
        assert_eq!(placement.draft_a(), Some(Vec2::new(50.0, 25.0)));
        assert!(!placement.update(Some(Vec2::new(500.0, 500.0)), &layer));
        placement.end_drag();
        assert!(!placement.is_dragging());

        // Возвращаем A в удобное место для проверки минимальной длины.
        placement.update(Some(Vec2::new(-20.0, 0.0)), &layer);
        placement.end_drag();
        let a_screen = Some((300.0, 300.0));

        // Нажатие внутри зоны захвата квадратика (±6 px) начинает таскание A, а не ставит B.
        let on_square = placement.press(
            press_at((305.0, 295.0), Vec2::new(-20.0, 0.0), a_screen),
            &mut layer,
        );
        assert_eq!(on_square, PlacementResult { finished: false, changed: false });
        assert!(placement.is_dragging());
        assert!(placement.update(Some(Vec2::new(-10.0, 0.0)), &layer));
        placement.end_drag();
        assert!(placement.draft_a().is_some());
        let current_a = placement.draft_a().unwrap();
        assert!((current_a - Vec2::new(-10.0, 0.0)).length() < 1e-4);

        // Клик слишком близко к A (меньше min_length = 10 м) вне зоны захвата не ставит B.
        let too_close = placement.press(
            press_at((340.0, 300.0), current_a + Vec2::new(3.0, 0.0), Some((305.0, 300.0))),
            &mut layer,
        );
        assert!(!too_close.finished);
        assert!(layer.baseline.is_none());

        // Клик мимо растра вне квадратика тоже не ставит B (точки должны быть на картинке).
        let outside_layer = placement.press(
            press_at((500.0, 300.0), Vec2::new(200.0, 0.0), Some((305.0, 300.0))),
            &mut layer,
        );
        assert!(!outside_layer.finished);
        assert!(layer.baseline.is_none());

        // Клик вне зоны захвата на картинке на достаточном удалении ставит B и завершает постановку.
        let done = placement.press(
            press_at((400.0, 300.0), Vec2::new(20.0, 0.0), Some((305.0, 300.0))),
            &mut layer,
        );
        assert_eq!(done, PlacementResult { finished: true, changed: true });
        let baseline = layer.baseline.expect("линия записана в слой");
        let (wa, wb) = baseline.world_points(&layer);
        assert!((wa - current_a).length() < 1e-3);
        assert!((wb - Vec2::new(20.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn escape_and_cancel_restore_previous_baseline_or_none() {
        // Слой с уже существующей линией: новая постановка прячет старую,
        // Esc откатывает перетаскивание или возвращает старую линию целиком.
        let mut layer = sample_layer();
        let original = Baseline::from_world(&layer, Vec2::new(-30.0, 0.0), Vec2::new(30.0, 0.0), 1.0).unwrap();
        layer.baseline = Some(original);

        let mut placement = BaselinePlacement::start(0, &mut layer);
        assert_eq!(layer.baseline, None, "на время постановки старая линия убрана");

        placement.press(press_at((10.0, 10.0), Vec2::new(-15.0, 0.0), None), &mut layer);
        placement.update(Some(Vec2::new(0.0, 5.0)), &layer);
        // Первый Esc во время таскания откатывает только перетаскивание (до нажатия A была (-15,0)).
        let exit_now = placement.escape(&mut layer);
        assert!(!exit_now, "Esc во время перетаскивания не выходит из режима");
        assert!(!placement.is_dragging());
        assert!((placement.draft_a().unwrap() - Vec2::new(-15.0, 0.0)).length() < 1e-4);
        assert_eq!(placement.stage(), BaselineStage::PointB);

        // Второй Esc вне перетаскивания выходит из режима и возвращает исходную линию.
        let exit_now = placement.escape(&mut layer);
        assert!(exit_now);
        assert_eq!(layer.baseline, Some(original));

        // Отмена без Esc (cancel) тоже возвращает исходную линию.
        let mut placement2 = BaselinePlacement::start(0, &mut layer);
        assert!(layer.baseline.is_none());
        placement2.cancel(&mut layer);
        assert_eq!(layer.baseline, Some(original));

        // А у слоя без прежней линии после отмены линии не остаётся.
        layer.baseline = None;
        let mut placement3 = BaselinePlacement::start(0, &mut layer);
        placement3.press(press_at((10.0, 10.0), Vec2::new(-15.0, 0.0), None), &mut layer);
        placement3.cancel(&mut layer);
        assert_eq!(layer.baseline, None);
    }

    #[test]
    fn removal_and_swap_track_target_layer() {
        let mut layer = sample_layer();
        let mut placement = BaselinePlacement::start(2, &mut layer);
        assert!(placement.adjust_after_removal(0));
        assert_eq!(placement.layer, 1);
        assert!(!placement.adjust_after_removal(1));

        let mut placement = BaselinePlacement::start(1, &mut layer);
        placement.adjust_after_swap(1, 3);
        assert_eq!(placement.layer, 3);
        placement.adjust_after_swap(0, 3);
        assert_eq!(placement.layer, 0);
    }

    #[test]
    fn overlay_squares_have_fixed_screen_size_and_line_connects_centers_on_z0() {
        let aspect = 16.0 / 9.0;
        let viewport = (1280, 720);
        let camera = Camera::framing(Vec3::ZERO, 300.0, aspect);
        let a = Vec2::new(-40.0, 10.0);
        let b = Vec2::new(60.0, -20.0);
        let far = Vec2::new(120.0, 80.0);

        let vertices = overlay_vertices(&[(a, b)], &[a, b, far], &camera, viewport);
        // Линия (2 вершины) + 3 квадратика по 8 вершин.
        assert_eq!(vertices.len(), 2 + 24);
        assert!(vertices.iter().all(|v| v.position[2] == SURFACE_Z));

        // Линия идёт ровно между центрами A и B.
        assert_eq!(vertices[0].position, [a.x, a.y, SURFACE_Z]);
        assert_eq!(vertices[1].position, [b.x, b.y, SURFACE_Z]);

        // Каждый квадратик при обратной проекции на экран даёт квадрат SQUARE_SIDE_PX.
        for square_index in 0..3 {
            let base = 2 + square_index * 8;
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for vertex in &vertices[base..base + 8] {
                let p = Vec3::from_array(vertex.position);
                let (sx, sy) = camera.world_to_screen(aspect, 1280.0, 720.0, p).expect("точка перед камерой");
                min_x = min_x.min(sx);
                max_x = max_x.max(sx);
                min_y = min_y.min(sy);
                max_y = max_y.max(sy);
            }
            assert!((max_x - min_x - SQUARE_SIDE_PX).abs() < 0.05, "ширина квадратика: {}", max_x - min_x);
            assert!((max_y - min_y - SQUARE_SIDE_PX).abs() < 0.05, "высота квадратика: {}", max_y - min_y);
        }

        // При нулевом размере окна вершин нет.
        assert!(overlay_vertices(&[(a, b)], &[a], &camera, (0, 720)).is_empty());
    }
}
