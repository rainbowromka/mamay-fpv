import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./App.css";

/// Состояние движка, отображаемое панелью. Панель не хранит документ сцены —
/// только состояние потока движка, переданное событием `engine-event`.
type EngineState =
  | { kind: "starting" }
  | { kind: "ready" }
  | { kind: "running" }
  | { kind: "scene-closed" }
  | { kind: "stopped" }
  | { kind: "failed"; message: string }
  | { kind: "panicked"; message: string };

/// Сериализованное событие состояния движка из Rust (`EngineEvent`).
type EngineEventPayload = {
  type: "ready" | "started" | "scene-window-closed" | "stopped" | "failed" | "panicked";
  message?: string;
};

/// Снимок состояния сцены из движка (`SceneSnapshot` в `src/panel.rs`).
/// Панель отображает только его и не хранит независимый документ сцены.
type RectDto = { min_x: number; min_y: number; max_x: number; max_y: number };

type RasterLayerDto = {
  index: number;
  name: string;
  path: string;
  opacity: number;
  bounds: RectDto;
};

type SceneSnapshot = { layers: RasterLayerDto[]; selected: number | null };

function toState(payload: EngineEventPayload): EngineState {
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

/// Форматирует размеры слоя на карте: ширина × высота в метрах.
function layerSize(layer: RasterLayerDto): string {
  const width = Math.round(layer.bounds.max_x - layer.bounds.min_x);
  const height = Math.round(layer.bounds.max_y - layer.bounds.min_y);
  return `${width} × ${height} м`;
}

export default function App() {
  const [state, setState] = useState<EngineState>({ kind: "starting" });
  const [snapshot, setSnapshot] = useState<SceneSnapshot | null>(null);
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let disposed = false;
    let unlistenEngine: (() => void) | undefined;
    let unlistenScene: (() => void) | undefined;

    // События, отправленные до подписки, теряются: запрашиваем текущий
    // статус движка и снимок сцены напрямую, дальше живём на push-событиях.
    invoke("engine_status").then((payload) => {
      if (!disposed && payload) {
        setState(toState(payload as EngineEventPayload));
      }
    });
    invoke("scene_snapshot").then((payload) => {
      if (!disposed && payload) {
        setSnapshot(payload as SceneSnapshot);
      }
    });

    listen<EngineEventPayload>("engine-event", (event) => {
      setState(toState(event.payload));
    }).then((stop) => {
      if (disposed) {
        stop();
      } else {
        unlistenEngine = stop;
      }
    });

    // Обновления списка растровых слоёв от движка (импорт, выбор, удаление,
    // горячие клавиши окна сцены). Список панели полностью повторяет снимок.
    listen<SceneSnapshot>("scene-event", (event) => {
      setSnapshot(event.payload);
    }).then((stop) => {
      if (disposed) {
        stop();
      } else {
        unlistenScene = stop;
      }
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
  async function runCommand(command: () => Promise<unknown>, success: string) {
    setBusy(true);
    setActionMessage(null);
    try {
      const result = await command();
      // Ответ со снимком — актуальнее запомненного: применяем сразу.
      if (result && typeof result === "object" && "layers" in result) {
        setSnapshot(result as SceneSnapshot);
      }
      setActionMessage(success);
    } catch (error) {
      setActionMessage(String(error));
    } finally {
      setBusy(false);
    }
  }

  const selected = snapshot?.selected ?? null;
  const layers = snapshot?.layers ?? [];

  return (
    <main className="panel">
      <h1>Мамай FPV</h1>
      <p className="subtitle">Панель редактора</p>
      <section className={stateClass(state)}>
        <span className="status-dot" aria-hidden="true" />
        <div>
          <p className="status-text">{STATE_TEXT[state.kind]}</p>
          {(state.kind === "failed" || state.kind === "panicked") && (
            <p className="status-detail">{state.message}</p>
          )}
        </div>
      </section>

      <section className="rasters">
        <div className="rasters-header">
          <h2>Растровые слои</h2>
          <button
            className="button"
            disabled={busy || state.kind !== "running"}
            onClick={() =>
              runCommand(() => invoke("import_raster"), "Растр импортирован")
            }
          >
            Импортировать растр
          </button>
        </div>

        {layers.length === 0 ? (
          <p className="rasters-empty">
            Слоёв нет. Импортируйте PNG или JPG кнопкой выше или клавишей I в окне сцены.
          </p>
        ) : (
          <ul className="layer-list">
            {layers.map((layer) => (
              <li key={layer.index}>
                <button
                  className={
                    layer.index === selected ? "layer layer-selected" : "layer"
                  }
                  disabled={busy}
                  onClick={() =>
                    runCommand(
                      () => invoke("select_raster", { index: layer.index }),
                      `Выбран слой «${layer.name}»`
                    )
                  }
                >
                  <span className="layer-name">
                    {layer.index + 1}. {layer.name}
                  </span>
                  <span className="layer-meta">
                    {layerSize(layer)} · непрозрачность {layer.opacity.toFixed(2)}
                  </span>
                  <span className="layer-path">{layer.path}</span>
                </button>
              </li>
            ))}
          </ul>
        )}

        <div className="rasters-footer">
          <button
            className="button button-danger"
            disabled={busy || selected === null}
            onClick={() =>
              runCommand(() => invoke("delete_raster", { index: selected }), "Слой удалён")
            }
          >
            Удалить выбранный
          </button>
        </div>
        {actionMessage && <p className="action-message">{actionMessage}</p>}
        <p className="hint">
          Горячие клавиши окна сцены: I — импорт, PageUp/PageDown — выбор, Delete — удаление.
        </p>
      </section>
    </main>
  );
}
