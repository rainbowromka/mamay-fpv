import { useEffect, useState } from "react";
import type { GroupScaleDto } from "./types";

type GroupActionsPanelProps = {
  groupMoveEnabled: boolean;
  groupScale: GroupScaleDto | null;
  disabled: boolean;
  onGroupMoveEnabledChange: (enabled: boolean) => void;
  onGroupScaleStart: () => void;
  onGroupScaleApply: (meters: string) => void;
};

function parseMeters(text: string): number | null {
  const normalized = text.trim().replace(/,/g, ".");
  if (!normalized) return null;
  if (!/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(normalized)) return null;
  const value = Number(normalized);
  return Number.isFinite(value) && value > 0 ? value : null;
}

export default function GroupActionsPanel({
  groupMoveEnabled,
  groupScale,
  disabled,
  onGroupMoveEnabledChange,
  onGroupScaleStart,
  onGroupScaleApply,
}: GroupActionsPanelProps) {
  const [expanded, setExpanded] = useState(false);
  const [metersText, setMetersText] = useState("");

  // Поле очищается после успешного «Применить» и после отмены по Esc: в обоих
  // случаях движок присылает снимок с group_scale = null. При ошибке валидации
  // сессия остаётся активной, и введённый текст не теряется.
  useEffect(() => {
    if (groupScale === null) {
      setMetersText("");
    }
  }, [groupScale]);

  const metersValue = parseMeters(metersText);
  const hasPoints = groupScale?.has_points ?? false;
  const canApply = !disabled && hasPoints && metersValue !== null;

  const handleStartScale = () => {
    setMetersText("");
    onGroupScaleStart();
  };

  const handleApplyScale = () => {
    if (canApply) {
      onGroupScaleApply(metersText);
    }
  };

  let scaleStepHint: string | null = null;
  if (groupScale !== null) {
    if (groupScale.pointing && !groupScale.has_point_a) {
      scaleStepHint = "Шаг 1 из 2: кликните левой кнопкой мыши первую точку в окне сцены.";
    } else if (groupScale.pointing) {
      scaleStepHint =
        "Шаг 2 из 2: кликните вторую точку. Если она ближе 20 пикселей к первой — клик не засчитывается.";
    }
  }

  const badge = groupMoveEnabled
    ? "сдвиг вкл."
    : groupScale
      ? groupScale.pointing
        ? "указание точек…"
        : "ввод метров…"
      : null;

  return (
    <div className="group-actions">
      <button
        type="button"
        className="group-actions-toggle"
        aria-expanded={expanded}
        onClick={() => setExpanded((value) => !value)}
      >
        <span>
          <span className="group-actions-chevron">{expanded ? "▾" : "▸"}</span>
          Общие действия с растрами
        </span>
        {badge && !expanded && <span className="group-actions-badge">{badge}</span>}
      </button>

      {expanded && (
        <div className="group-actions-body">
          <h3 className="group-block-title">Сдвиг всех</h3>
          <button
            type="button"
            className={groupMoveEnabled ? "button button-active" : "button"}
            aria-pressed={groupMoveEnabled}
            disabled={disabled}
            onClick={() => onGroupMoveEnabledChange(!groupMoveEnabled)}
          >
            Двигать все растры
          </button>
          <p className="hint">
            Включите режим и зажмите левую кнопку мыши в любой точке окна сцены
            (можно на пустом месте) — все растры сдвинутся вместе, включая скрытые
            галочкой. Размеры, углы и базисные линии на картинках не меняются.
            Esc во время перетаскивания откатывает текущий жест, Esc вне него
            выключает режим. С «Режимом привязки» и «Перемещением/Поворотом»
            отдельного растра не совместим (включается что-то одно).
          </p>

          <div className="group-scale-block">
            <h3 className="group-block-title">Масштаб по метрам</h3>
            <div className="group-scale-buttons">
              <button
                type="button"
                className={groupScale?.pointing ? "button button-active" : "button"}
                disabled={disabled}
                onClick={handleStartScale}
              >
                {groupScale ? "Указать заново" : "Указать две точки"}
              </button>
            </div>
            {scaleStepHint && <p className="group-scale-step">{scaleStepHint}</p>}

            {hasPoints && groupScale?.length_meters != null && (
              <p className="group-scale-length">
                Длина отрезка на сцене: {groupScale.length_meters.toFixed(1)} м
              </p>
            )}

            <label className="group-scale-label">
              <span>Реальное расстояние, м</span>
              <input
                type="text"
                inputMode="decimal"
                className="text-input"
                placeholder="Например, 150 или 150,5"
                value={metersText}
                disabled={disabled || !hasPoints}
                onChange={(event) => setMetersText(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && canApply) handleApplyScale();
                }}
              />
            </label>

            {metersText.trim() !== "" && metersValue === null && (
              <p className="group-scale-error">
                Введите положительное число, например 150 или 150,5. Точки остаются на месте.
              </p>
            )}

            <div className="group-scale-buttons">
              <button
                type="button"
                className="button"
                disabled={!canApply}
                onClick={handleApplyScale}
              >
                Применить
              </button>
            </div>

            <p className="hint">
              Поставьте две опорные точки на сцене (например, вдоль известного участка),
              введите реальное расстояние между ними в метрах и нажмите «Применить».
              Все растры (включая скрытые) масштабируются относительно середины отрезка
              с сохранением взаимного положения, углов и базисных линий. После применения
              маркеры исчезают. Esc убирает неприменённые точки без изменения сцены.
              Клавиша T работает на всех этапах. С «Сдвигом всех», «Режимом привязки»
              и инструментами отдельного растра режим не совместим.
            </p>
          </div>
        </div>
      )}
    </div>
  );
}
