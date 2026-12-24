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

export type RasterLayerDto = {
  index: number;
  name: string;
  path: string;
  opacity: number;
  visible: boolean;
  bounds: RectDto;
};

export type SceneSnapshot = {
  show_surface: boolean;
  show_grid: boolean;
  show_rasters: boolean;
  layers: RasterLayerDto[];
  selected: number | null;
};

export type TabId = "surface" | "rasters" | "statuses";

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
