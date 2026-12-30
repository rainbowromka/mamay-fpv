import type { StructuralLineDraftDto } from "./types";

type StructuralLinesPanelProps = {
  showStructuralLines: boolean;
  draft: StructuralLineDraftDto | null;
  disabled: boolean;
  onShowChange: (visible: boolean) => void;
  onStart: () => void;
  onColorChange: (color: string) => void;
  onSave: () => void;
  onCancel: () => void;
};

export default function StructuralLinesPanel({
  showStructuralLines,
  draft,
  disabled,
  onShowChange,
  onStart,
  onColorChange,
  onSave,
  onCancel,
}: StructuralLinesPanelProps) {
  const hidden = !showStructuralLines;

  return (
    <div className="scene-block structural-lines-panel">
      <h2 className="group-block-title">Структурные линии</h2>

      <label className="checkbox-row" title="Скрывает все структурные линии и их квадратики, отменяет незавершённый черновик">
        <input
          type="checkbox"
          checked={showStructuralLines}
          disabled={disabled}
          onChange={(event) => onShowChange(event.target.checked)}
        />
        <span>Показывать структурные линии</span>
      </label>
      <p className="hint">
        Линии лежат на Z = 0 поверх растров и сетки и не зависят от перемещения, поворота, масштаба,
        скрытия и удаления растров. Снятие галочки скрывает их и отменяет текущий черновик.
      </p>

      {draft === null ? (
        <>
          <div className="raster-card-actions">
            <button
              type="button"
              className="button"
              disabled={disabled || hidden}
              title={hidden ? "Включите галочку «Показывать структурные линии»" : "Начать рисование новой ломаной на плоскости Z = 0"}
              onClick={onStart}
            >
              Новая структурная линия
            </button>
          </div>
          <p className="hint">
            {hidden
              ? "Кнопка неактивна, пока выключена галочка «Показывать структурные линии»."
              : "Работает и на пустой сцене без растров, и по нескольким растрам сразу. Клик ЛКМ ставит вершину."}
          </p>
        </>
      ) : (
        <>
          <div className="structural-color-row">
            <label className="structural-color-label">
              <span>Цвет линии</span>
              <input
                type="color"
                value={draft.color}
                disabled={disabled}
                onChange={(event) => onColorChange(event.target.value)}
              />
            </label>
            <span className="layer-meta">Точек: {draft.point_count}</span>
          </div>
          <div className="raster-card-actions">
            <button
              type="button"
              className="button"
              disabled={disabled || !draft.can_save}
              title={draft.can_save ? "Сохранить линию в сцену (Enter)" : "Нужно поставить не меньше 2 точек"}
              onClick={onSave}
            >
              Сохранить
            </button>
            <button
              type="button"
              className="button button-danger"
              disabled={disabled}
              title="Отменить черновик и выйти из рисования (Esc или Del)"
              onClick={onCancel}
            >
              Удалить
            </button>
          </div>
          <p className="hint">
            ЛКМ — поставить точку (не ближе 10 px к предыдущей). Enter — сохранить (от 2 точек; после
            сохранения линия не выделяется). Backspace — удалить последнюю точку. Esc или Del — отменить
            черновик целиком без записи в историю («Удалить» в панели — то же самое). Камера: ПКМ — обзор,
            СКМ — сдвиг, колесо — зум, WASD/Q/E + Shift — движение, T — полупрозрачность растров.
          </p>
        </>
      )}
    </div>
  );
}
