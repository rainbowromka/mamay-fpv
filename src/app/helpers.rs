use super::*;

/// Находит точку поверхности сцены под указателем: пересечение луча
/// с плоскостью XY, если оно лежит в границах сцены; `None`, если луч не
/// попадает в поверхность.
pub(super) fn pointer_hit(
    camera: &Camera,
    scene: &SceneDocument,
    viewport: (u32, u32),
    cursor: (f32, f32),
) -> Option<glam::Vec3> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let ray = camera.screen_to_ray(aspect, width as f32, height as f32, cursor.0, cursor.1);
    let t = ray.horizontal_plane_intersection(SURFACE_Z)?;
    let point = ray.at(t);
    scene.contains_xy(point).then_some(point)
}

/// Расстояние от камеры до точки под указателем вдоль луча: пересечение
/// с плоскостью XY без проверки границ сцены (колесо и pan работают и за
/// краем карты); `None`, если луч не пересекает плоскость перед камерой.
pub(super) fn pointer_focus_distance(
    camera: &Camera,
    viewport: (u32, u32),
    cursor: (f32, f32),
) -> Option<f32> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let ray = camera.screen_to_ray(aspect, width as f32, height as f32, cursor.0, cursor.1);
    ray.horizontal_plane_intersection(SURFACE_Z)
}

/// Точка пересечения луча курсора с плоскостью `SURFACE_Z` в координатах XY
/// без проверки границ карты: растр можно вытащить и за пределы сцены,
/// а клик мимо границ сцены всё равно проверяется попаданием в прямоугольник
/// целевого слоя.
pub(super) fn pointer_ground_point(
    camera: &Camera,
    viewport: (u32, u32),
    cursor: (f32, f32),
) -> Option<glam::Vec2> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let ray = camera.screen_to_ray(aspect, width as f32, height as f32, cursor.0, cursor.1);
    ray.horizontal_plane_intersection(SURFACE_Z)
        .map(|t| ray.at(t).truncate())
}

/// Переводит длину в экранных пикселях в метры на плоскости `SURFACE_Z` вблизи
/// мировой точки `world`: отрезок экрана `px` по диагонали проецируется на
/// плоскость. Если точка за камерой — безопасный минимум 0.5 м.
pub(super) fn screen_length_to_world(
    camera: &Camera,
    viewport: (u32, u32),
    world: glam::Vec2,
    px: f32,
) -> f32 {
    let (vw, vh) = (viewport.0.max(1) as f32, viewport.1.max(1) as f32);
    let aspect = vw / vh;
    let Some((sx, sy)) = camera.world_to_screen(aspect, vw, vh, world.extend(SURFACE_Z)) else {
        return 0.5;
    };
    let offset = px * std::f32::consts::FRAC_1_SQRT_2;
    let ray_a = camera.screen_to_ray(aspect, vw, vh, sx, sy);
    let ray_b = camera.screen_to_ray(aspect, vw, vh, sx + offset, sy + offset);
    let (Some(ta), Some(tb)) = (
        ray_a.horizontal_plane_intersection(SURFACE_Z),
        ray_b.horizontal_plane_intersection(SURFACE_Z),
    ) else {
        return 0.5;
    };
    let length = (ray_b.at(tb).truncate() - ray_a.at(ta).truncate()).length();
    if length.is_finite() && length > 0.0 {
        length
    } else {
        0.5
    }
}

/// Формирует текст диагностики для заголовка окна: позиция и направление
/// камеры, а также точка сцены под указателем (или «мимо»).
pub(super) fn diagnostics_text(
    camera: &Camera,
    scene: &SceneDocument,
    viewport: (u32, u32),
    cursor: Option<(f32, f32)>,
) -> (String, Option<glam::Vec3>) {
    let position = camera.position;
    let direction = (camera.target - camera.position).normalize_or_zero();
    let mut text = format!(
        "{WINDOW_TITLE} | камера ({:.2}, {:.2}, {:.2}) | взгляд ({:.2}, {:.2}, {:.2})",
        position.x, position.y, position.z, direction.x, direction.y, direction.z
    );
    let hit = cursor.and_then(|cursor| pointer_hit(camera, scene, viewport, cursor));
    match hit {
        Some(point) => {
            text.push_str(&format!(
                " | указатель ({:.2}, {:.2}, {:.2})",
                point.x, point.y, point.z
            ));
        }
        None => text.push_str(" | указатель: мимо"),
    }
    (text, hit)
}

pub(super) fn window_attributes(geometry: Option<SceneWindowGeometry>) -> WindowAttributes {
    let attributes = Window::default_attributes()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(
            f64::from(INITIAL_WIDTH),
            f64::from(INITIAL_HEIGHT),
        ));
    match geometry {
        Some(SceneWindowGeometry {
            x,
            y,
            width,
            height,
        }) => attributes
            .with_position(PhysicalPosition::new(x, y))
            .with_inner_size(PhysicalSize::new(width, height)),
        None => attributes,
    }
}

/// Физический код клавиши переключения режима полупрозрачности (`T`, не зависит от раскладки).
pub(super) fn is_opacity_toggle_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::KeyT)
}

/// Сопоставляет физические клавиши клавишам перемещения камеры редактора.
pub(super) fn move_key_for(code: KeyCode) -> Option<MoveKey> {
    match code {
        KeyCode::KeyW | KeyCode::ArrowUp => Some(MoveKey::Forward),
        KeyCode::KeyS | KeyCode::ArrowDown => Some(MoveKey::Back),
        KeyCode::KeyA | KeyCode::ArrowLeft => Some(MoveKey::Left),
        KeyCode::KeyD | KeyCode::ArrowRight => Some(MoveKey::Right),
        KeyCode::KeyQ => Some(MoveKey::Up),
        KeyCode::KeyE => Some(MoveKey::Down),
        _ => None,
    }
}

pub(super) fn is_boost_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::ShiftLeft | KeyCode::ShiftRight)
}

/// Дополнение заголовка окна со списком растровых слоёв: имена через
/// запятую, выбранный слой в квадратных скобках; пустой список — пустая строка.
pub(super) fn layers_summary(scene: &SceneDocument, selected: Option<usize>) -> String {
    if scene.raster_layers.is_empty() {
        return String::new();
    }
    let names = scene
        .raster_layers
        .iter()
        .enumerate()
        .map(|(index, layer)| {
            let label = layer.list_label(index);
            if Some(index) == selected {
                format!("[{label}]")
            } else {
                label
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(" | слои: {names}")
}

/// Дополнение заголовка окна с сообщением об ошибке импорта.
pub(super) fn status_suffix(status: Option<&str>) -> String {
    status
        .map(|text| format!(" | ⚠ {text}"))
        .unwrap_or_default()
}
