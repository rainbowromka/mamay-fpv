import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import RastersTab from "./RastersTab";
import SceneTab from "./SceneTab";
import StatusesTab from "./StatusesTab";
import SurfaceTab from "./SurfaceTab";
import {
  type EngineEventPayload,
  type EngineState,
  type RasterEditKind,
  type RasterLayerDto,
  type SceneSnapshot,
  type TabId,
  toState,
} from "./types";
import "./App.css";

const STATE_TEXT: Record<EngineState["kind"], string> = {
  starting: "Движок запускается…",
  ready: "Движок готов — создаём сцену…",
  running: "Движок работает",
  "scene-closed": "Окно сцены закрыто — движок остановлен",
  stopped: "Движок остановлен",
  failed: "Ошибка движка",
  panicked: "Паника потока движка",
};

function stateClass(state: EngineState): string {
  switch (state.kind) {
    case "running":
      return "status status-ok";
    case "starting":
    case "ready":
      return "status status-wait";
    case "scene-closed":
    case "stopped":
      return "status status-idle";
    case "failed":
    case "panicked":
      return "status status-error";
  }
}

export default function App() {
  const [state, setState] = useState<EngineState>({ kind: "starting" });
  const [snapshot, setSnapshot] = useState<SceneSnapshot | null>(null);
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [activeTab, setActiveTab] = useState<TabId>("rasters");

  useEffect(() => {
    let disposed = false;
    let unlistenEngine: (() => void) | undefined;
    let unlistenScene: (() => void) | undefined;

    // События, отправленные до подписки, теряются: запрашиваем текущий
    // статус движка и снимок сцены напрямую, дальше живём на push-событиях.
    invoke("engine_status")
      .then((payload) => {
        if (!disposed && payload) {
          setState(toState(payload as EngineEventPayload));
        }
      })
      .catch((error) => {
        if (!disposed) setActionMessage(`Не удалось получить статус движка: ${String(error)}`);
      });
    invoke("scene_snapshot")
      .then((payload) => {
        if (!disposed && payload) {
          setSnapshot(payload as SceneSnapshot);
        }
      })
      .catch((error) => {
        if (!disposed) setActionMessage(`Не удалось получить снимок сцены: ${String(error)}`);
      });

    listen<EngineEventPayload>("engine-event", (event) => {
      setState(toState(event.payload));
    })
      .then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlistenEngine = stop;
        }
      })
      .catch((error) => {
        if (!disposed) setActionMessage(`Не удалось подписаться на события движка: ${String(error)}`);
      });

    // Обновления снимка сцены от движка (импорт, выбор, удаление, флаги
    // видимости, горячие клавиши окна сцены).
    listen<SceneSnapshot>("scene-event", (event) => {
      setSnapshot(event.payload);
    })
      .then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlistenScene = stop;
        }
      })
      .catch((error) => {
        if (!disposed) setActionMessage(`Не удалось подписаться на изменения сцены: ${String(error)}`);
      });

    // Панель отрисовалась: просим движок создать окно сцены. До этой
    // команды движок живёт без окна и ждёт команд панели.
    invoke("new_scene")
      .then((payload) => {
        if (disposed) return;
        setState({ kind: "running" });
        if (payload && typeof payload === "object" && "layers" in payload) {
          setSnapshot(payload as SceneSnapshot);
        }
      })
      .catch((error) => {
        if (!disposed) {
          setState({ kind: "failed", message: String(error) });
        }
      });
    return () => {
      disposed = true;
      unlistenEngine?.();
      unlistenScene?.();
    };
  }, []);

  /// Отправляет команду панели, показывает результат или понятную ошибку.
  /// Панель не считает отправку успехом: ждём ответ движка.
  async function runCommand(
    command: () => Promise<unknown>,
    success: string | null
  ): Promise<void> {
    setBusy(true);
    setActionMessage(null);
    try {
      const result = await command();
      // Ответ со снимком — актуальнее запомненного: применяем сразу.
      if (result && typeof result === "object" && "layers" in result) {
        setSnapshot(result as SceneSnapshot);
      }
      if (success !== null) {
        setActionMessage(success);
      }
    } catch (error) {
      setActionMessage(String(error));
    } finally {
      setBusy(false);
    }
  }

  const selected = snapshot?.selected ?? null;
  const layers = snapshot?.layers ?? [];
  const showSurface = snapshot?.show_surface ?? true;
  const showWireframe = snapshot?.show_wireframe ?? false;
  const surfaceAboveRasters = snapshot?.surface_above_rasters ?? false;
  const surfaceOpacity = snapshot?.surface_opacity ?? 1;
  const surfaceGridStep = snapshot?.surface_grid_step ?? 50;
  const surfaceBuilt = snapshot?.surface_built ?? false;
  const surfaceDirty = snapshot?.surface_dirty ?? false;
  const surfaceVertexCount = snapshot?.surface_vertex_count ?? 0;
  const surfaceTriangleCount = snapshot?.surface_triangle_count ?? 0;
  const showGrid = snapshot?.show_grid ?? true;
  const showRasters = snapshot?.show_rasters ?? true;
  const baselineModeEnabled = snapshot?.baseline_mode_enabled ?? false;
  const groupMoveEnabled = snapshot?.group_move_enabled ?? false;
  const groupScale = snapshot?.group_scale ?? null;
  const editMode = snapshot?.edit_mode ?? null;
  const baselinePlacement = snapshot?.baseline_placement ?? null;
  const rasterOpacityEnabled = snapshot?.raster_opacity_enabled ?? false;
  const showStructuralLines = snapshot?.show_structural_lines ?? true;
  const structuralLineDraft = snapshot?.structural_line_draft ?? null;
  const selectedStructuralLine = snapshot?.selected_structural_line ?? null;
  const engineReady = state.kind === "running";

  return (
    <main className="panel">
      <section className={stateClass(state)}>
        <span className="status-dot" aria-hidden="true" />
        <div>
          <p className="status-text">{STATE_TEXT[state.kind]}</p>
          {(state.kind === "failed" || state.kind === "panicked") && (
            <p className="status-detail">{state.message}</p>
          )}
        </div>
      </section>

      <nav className="tabs" aria-label="Разделы панели">
        <button
          type="button"
          className={activeTab === "scene" ? "tab tab-active" : "tab"}
          onClick={() => setActiveTab("scene")}
        >
          Сцена
        </button>
        <button
          type="button"
          className={activeTab === "surface" ? "tab tab-active" : "tab"}
          onClick={() => setActiveTab("surface")}
        >
          Поверхность
        </button>
        <button
          type="button"
          className={activeTab === "rasters" ? "tab tab-active" : "tab"}
          onClick={() => setActiveTab("rasters")}
        >
          Растры
        </button>
        <button
          type="button"
          className={activeTab === "statuses" ? "tab tab-active" : "tab"}
          onClick={() => setActiveTab("statuses")}
        >
          Статусы
        </button>
      </nav>

      {activeTab === "surface" && (
        <SurfaceTab
          showSurface={showSurface}
          showWireframe={showWireframe}
          surfaceAboveRasters={surfaceAboveRasters}
          surfaceOpacity={surfaceOpacity}
          surfaceGridStep={surfaceGridStep}
          surfaceBuilt={surfaceBuilt}
          surfaceDirty={surfaceDirty}
          surfaceVertexCount={surfaceVertexCount}
          surfaceTriangleCount={surfaceTriangleCount}
          showGrid={showGrid}
          showStructuralLines={showStructuralLines}
          structuralLineDraft={structuralLineDraft}
          selectedStructuralLine={selectedStructuralLine}
          disabled={busy || !engineReady}
          actionMessage={actionMessage}
          onSurfaceChange={(visible) =>
            runCommand(() => invoke("set_surface_visible", { visible }), null)
          }
          onWireframeChange={(visible) =>
            runCommand(() => invoke("set_terrain_wireframe_visible", { visible }), null)
          }
          onAboveRastersChange={(above) =>
            runCommand(() => invoke("set_surface_above_rasters", { above }), null)
          }
          onSurfaceOpacityChange={(opacity) => {
            invoke("set_surface_opacity", { opacity })
              .then((result) => {
                if (result && typeof result === "object" && "layers" in result) {
                  setSnapshot(result as SceneSnapshot);
                }
              })
              .catch((error) => setActionMessage(String(error)));
          }}
          onSurfaceGridStepChange={(stepText) =>
            runCommand(() => invoke("set_surface_grid_step", { step: stepText }), null)
          }
          onTerrainBuild={() =>
            runCommand(() => invoke("build_terrain_surface"), "Поверхность построена")
          }
          onGridChange={(visible) =>
            runCommand(() => invoke("set_grid_visible", { visible }), null)
          }
          onStructuralLinesShowChange={(visible) =>
            runCommand(() => invoke("set_structural_lines_visible", { visible }), null)
          }
          onStructuralLineStart={() =>
            runCommand(() => invoke("start_structural_line"), null)
          }
          onStructuralLineColorChange={(color) => {
            invoke("set_structural_line_color", { color })
              .then((result) => {
                if (result && typeof result === "object" && "layers" in result) {
                  setSnapshot(result as SceneSnapshot);
                }
              })
              .catch((error) => setActionMessage(String(error)));
          }}
          onStructuralLineSave={() =>
            runCommand(() => invoke("save_structural_line"), null)
          }
          onStructuralLineCancel={() =>
            runCommand(() => invoke("cancel_structural_line"), null)
          }
          onSelectedStructuralLineColorChange={(color) => {
            invoke("set_selected_structural_line_color", { color })
              .then((result) => {
                if (result && typeof result === "object" && "layers" in result) {
                  setSnapshot(result as SceneSnapshot);
                }
              })
              .catch((error) => setActionMessage(String(error)));
          }}
          onSelectedStructuralLineSave={() =>
            runCommand(() => invoke("save_selected_structural_line"), null)
          }
          onSelectedStructuralVertexDelete={() =>
            runCommand(() => invoke("delete_selected_structural_vertex"), null)
          }
          onSelectedStructuralLineDelete={() =>
            runCommand(() => invoke("delete_selected_structural_line"), "Структурная линия удалена")
          }
          onSelectedStructuralContinuationStart={(fromStart) =>
            runCommand(() => invoke("start_structural_line_continuation", { fromStart }), null)
          }
          onSelectedStructuralContinuationExit={() =>
            runCommand(() => invoke("exit_structural_line_continuation"), null)
          }
        />
      )}

      {activeTab === "rasters" && (
        <RastersTab
          showRasters={showRasters}
          baselineModeEnabled={baselineModeEnabled}
          groupMoveEnabled={groupMoveEnabled}
          groupScale={groupScale}
          rasterOpacityEnabled={rasterOpacityEnabled}
          layers={layers}
          selected={selected}
          editMode={editMode}
          baselinePlacement={baselinePlacement}
          busy={busy}
          engineReady={engineReady}
          actionMessage={actionMessage}
          onShowRastersChange={(visible) =>
            runCommand(() => invoke("set_rasters_visible", { visible }), null)
          }
          onBaselineModeEnabledChange={(enabled) =>
            runCommand(() => invoke("set_baseline_mode_enabled", { enabled }), null)
          }
          onGroupMoveEnabledChange={(enabled) =>
            runCommand(() => invoke("set_group_move_enabled", { enabled }), null)
          }
          onGroupScaleStart={() =>
            runCommand(() => invoke("start_group_scale"), null)
          }
          onGroupScaleApply={(meters) =>
            runCommand(() => invoke("apply_group_scale", { meters }), "Растры отмасштабированы по метрам")
          }
          onBaselineOptionsChange={(index, scale, rotate) =>
            runCommand(
              () => invoke("set_baseline_options", { index, scale, rotate }),
              null
            )
          }
          onImport={() =>
            runCommand(() => invoke("import_raster"), "Растр импортирован")
          }
          onSelect={(layer: RasterLayerDto) =>
            runCommand(
              () => invoke("select_raster", { index: layer.index }),
              `Выбран слой «${layer.name}»`
            )
          }
          onDelete={(index) =>
            runCommand(() => invoke("delete_raster", { index }), "Слой удалён")
          }
          onLayerVisibilityChange={(index, visible) =>
            runCommand(() => invoke("set_raster_visible", { index, visible }), null)
          }
          onEditModeChange={(kind: RasterEditKind, index, enabled) =>
            runCommand(
              () =>
                invoke("set_raster_edit_mode", {
                  kind,
                  index: enabled ? index : null,
                }),
              null
            )
          }
          onMoveOrder={(index, up) =>
            runCommand(() => invoke("move_raster_layer", { index, up }), null)
          }
          onRasterOpacityEnabledChange={(enabled) =>
            runCommand(() => invoke("set_raster_opacity_enabled", { enabled }), null)
          }
          onLayerOpacityChange={(index, opacity) => {
            invoke("set_raster_layer_opacity", { index, opacity })
              .then((result) => {
                if (result && typeof result === "object" && "layers" in result) {
                  setSnapshot(result as SceneSnapshot);
                }
              })
              .catch((error) => setActionMessage(String(error)));
          }}
          onBaselinePlacementChange={(index, enabled) =>
            runCommand(
              () =>
                invoke("set_baseline_placement", {
                  index: enabled ? index : null,
                }),
              null
            )
          }
        />
      )}

      {activeTab === "scene" && (
        <SceneTab
          scenePath={snapshot?.scene_path ?? null}
          canUndo={snapshot?.can_undo ?? false}
          canRedo={snapshot?.can_redo ?? false}
          missingPaths={layers
            .filter((layer) => layer.image_missing)
            .map((layer) => layer.path)}
          disabled={busy || !engineReady}
          actionMessage={actionMessage}
          onSave={(saveAs) =>
            runCommand(() => invoke("save_scene", { saveAs }), "Сцена сохранена")
          }
          onLoad={() =>
            runCommand(() => invoke("load_scene"), "Сцена загружена")
          }
          onUndo={() =>
            runCommand(() => invoke("undo_operation"), "Операция отменена")
          }
          onRedo={() =>
            runCommand(() => invoke("redo_operation"), "Операция повторена")
          }
        />
      )}

      {activeTab === "statuses" && <StatusesTab />}
    </main>
  );
}
