// Состояние движка и снимок сцены, которые панель получает от Rust.
// Панель не хранит независимый документ сцены — только последний снимок.

export type EngineState =
  | { kind: "starting" }
  | { kind: "ready" }
  | { kind: "running" }
  | { kind: "scene-closed" }
  | { kind: "stopped" }
  | { kind: "failed"; message: string }
  | { kind: "panicked"; message: string };

export type EngineEventPayload = {
  type: "ready" | "started" | "scene-window-closed" | "stopped" | "failed" | "panicked";
  message?: string;
};

export type RectDto = { min_x: number; min_y: number; max_x: number; max_y: number };

export type RasterEditKind = "move" | "rotate" | "scale";

export type RasterEditModeDto = {
  kind: RasterEditKind;
  /** Индекс слоя в документе движка (не позиция в списке панели). */
  layer: number;
};

export type BaselineStage = "point_a" | "point_b";

export type BaselinePlacementDto = {
  /** Индекс слоя в документе движка, на котором идёт постановка. */
  layer: number;
  stage: BaselineStage;
};

export type RasterLayerDto = {
  /** Индекс слоя в документе движка для команд (рисуется в порядке индексов). */
  index: number;
  name: string;
  path: string;
  opacity: number;
  visible: boolean;
  bounds: RectDto;
  /** Угол поворота в градусах (0…360). */
  rotation: number;
  /** Построена ли у слоя базисная линия. */
  has_baseline: boolean;
  /** Масштабировать растр при перетаскивании точек линии привязки. */
  baseline_scale: boolean;
  /** Поворачивать растр при перетаскивании точек линии привязки. */
  baseline_rotate: boolean;
  /** Файл картинки не найден: на сцене рисуется плейсхолдер. */
  image_missing: boolean;
};

export type GroupScaleDto = {
  /** Идёт ли указание точек (вторая точка ещё не поставлена). */
  pointing: boolean;
  /** Поставлена ли первая опорная точка. */
  has_point_a: boolean;
  /** Поставлены ли обе опорные точки. */
  has_points: boolean;
  /** Текущая длина опорного отрезка на сцене в метрах (null без двух точек). */
  length_meters: number | null;
};

export type StructuralLineDraftDto = {
  /** Число поставленных мировых точек черновика. */
  point_count: number;
  /** Текущий цвет черновика в формате `#rrggbb`. */
  color: string;
  /** Доступно ли сохранение (не меньше 2 точек). */
  can_save: boolean;
};

export type StructuralLineContinuationDto = {
  /** Продолжение от начала линии (true) или от конца (false). */
  from_start: boolean;
  /** Сколько точек добавлено в текущем продолжении. */
  added_count: number;
};

export type SelectedStructuralLineDto = {
  /** Индекс линии в документе движка. */
  index: number;
  point_count: number;
  /** Текущий цвет линии в формате `#rrggbb`. */
  color: string;
  /** Индекс выбранной вершины внутри линии (null — вершина не выбрана). */
  selected_vertex: number | null;
  /** Можно ли удалить вершину (выбрана вершина и останется ≥ 2 точек). */
  can_delete_vertex: boolean;
  /** Активное продолжение линии (null вне режима продолжения). */
  continuation: StructuralLineContinuationDto | null;
  /** Встроена в построенную поверхность: форма, цвет и удаление заблокированы. */
  embedded: boolean;
};

export type SceneSnapshot = {
  /** Галочка «Поверхность» (заливка поверхности / прежний белый квадрат). */
  show_surface: boolean;
  /** Галочка «Сетка» (каркас рёбер построенной треугольной сетки поверх растров). */
  show_wireframe: boolean;
  /** Галочка «Поверх растров» (заливка поверхности поверх слоя растров). */
  surface_above_rasters: boolean;
  /** Непрозрачность заливки поверхности (0…1). */
  surface_opacity: number;
  /** Шаг построения сетки в метрах (применяется кнопкой построения). */
  surface_grid_step: number;
  /** Построена ли треугольная сетка поверхности. */
  surface_built: boolean;
  /** Линии или шаг изменились после последнего построения сетки. */
  surface_dirty: boolean;
  surface_vertex_count: number;
  surface_triangle_count: number;
  show_grid: boolean;
  show_rasters: boolean;
  /** Включён ли общий режим привязки по базисным линиям. */
  baseline_mode_enabled: boolean;
  /** Включён ли режим группового сдвига всех растров разом. */
  group_move_enabled: boolean;
  /** Включён ли режим полупрозрачности (иначе все растры рисуются 100% непрозрачными). */
  raster_opacity_enabled: boolean;
  /** Слои от верхнего на сцене к нижнему (новый импортированный — первым). */
  layers: RasterLayerDto[];
  selected: number | null;
  edit_mode: RasterEditModeDto | null;
  baseline_placement: BaselinePlacementDto | null;
  group_scale: GroupScaleDto | null;
  /** Показывать ли структурные линии и квадратики их вершин. */
  show_structural_lines: boolean;
  /** Черновик рисуемой линии (null вне режима рисования). */
  structural_line_draft: StructuralLineDraftDto | null;
  /** Выделенная для редактирования линия (null вне выделения). */
  selected_structural_line: SelectedStructuralLineDto | null;
  /** Путь последнего сохранения/загрузки сцены (null — ещё не сохранялась). */
  scene_path: string | null;
  can_undo: boolean;
  can_redo: boolean;
};

export type TabId = "scene" | "surface" | "rasters" | "statuses";

export function toState(payload: EngineEventPayload): EngineState {
  switch (payload.type) {
    case "ready":
      return { kind: "ready" };
    case "started":
      return { kind: "running" };
    case "scene-window-closed":
      return { kind: "scene-closed" };
    case "stopped":
      return { kind: "stopped" };
    case "failed":
      return { kind: "failed", message: payload.message ?? "неизвестная ошибка" };
    case "panicked":
      return { kind: "panicked", message: payload.message ?? "паника без сообщения" };
  }
}
