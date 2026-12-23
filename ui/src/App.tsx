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

export default function App() {
  const [state, setState] = useState<EngineState>({ kind: "starting" });

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    // События, отправленные до подписки, теряются: запрашиваем текущий
    // статус движка напрямую, дальше живём на push-событиях.
    invoke("engine_status").then((payload) => {
      if (!disposed && payload) {
        setState(toState(payload as EngineEventPayload));
      }
    });

    listen<EngineEventPayload>("engine-event", (event) => {
      setState(toState(event.payload));
    }).then((stop) => {
      if (disposed) {
        stop();
      } else {
        unlisten = stop;
      }
    });

    // Панель отрисовалась: просим движок создать окно сцены. До этой
    // команды движок живёт без окна и ждёт команд панели.
    invoke("new_scene").catch((error) => {
      if (!disposed) {
        setState({ kind: "failed", message: String(error) });
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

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
    </main>
  );
}
