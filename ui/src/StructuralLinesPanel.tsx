import type { SelectedStructuralLineDto, StructuralLineDraftDto } from "./types";

type StructuralLinesPanelProps = {
  showStructuralLines: boolean;
  draft: StructuralLineDraftDto | null;
  selectedLine: SelectedStructuralLineDto | null;
  disabled: boolean;
  onShowChange: (visible: boolean) => void;
  onStart: () => void;
  onColorChange: (color: string) => void;
  onSave: () => void;
  onCancel: () => void;
  onSelectedColorChange: (color: string) => void;
  onSelectedSave: () => void;
  onSelectedDeleteVertex: () => void;
  onSelectedDeleteLine: () => void;
  onSelectedStartContinuation: (fromStart: boolean) => void;
  onSelectedExitContinuation: () => void;
};

export default function StructuralLinesPanel({
  showStructuralLines,
  draft,
  selectedLine,
  disabled,
  onShowChange,
  onStart,
  onColorChange,
  onSave,
  onCancel,
  onSelectedColorChange,
  onSelectedSave,
  onSelectedDeleteVertex,
  onSelectedDeleteLine,
  onSelectedStartContinuation,
  onSelectedExitContinuation,
}: StructuralLinesPanelProps) {
  const hidden = !showStructuralLines;

  return (
    <div className="scene-block structural-lines-panel">
      <h2 className="group-block-title">Структурные линии</h2>

      <label className="checkbox-row" title="Скрывает все структурные линии и их квадратики, отменяет незавершённый черновик и снимает выделение линии">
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
        скрытия и удаления растров. Снятие галочки скрывает их и сбрасывает текущий черновик или выделение.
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
              : "Клик ЛКМ вне черновика по сохранённой линии выделяет её для правки."}
          </p>

          {selectedLine !== null && selectedLine.continuation !== null && (
            <div className="structural-selected-card">
              <h3 className="structural-selected-title">
                Продолжение {selectedLine.continuation.from_start ? "от начала" : "от конца"} · линия №
                {selectedLine.index + 1}
              </h3>
              <div className="structural-color-row">
                <span className="layer-meta">Точек: {selectedLine.point_count}</span>
                <span className="layer-meta">
                  Добавлено: {selectedLine.continuation.added_count}
                </span>
              </div>
              <div className="raster-card-actions">
                <button
                  type="button"
                  className="button"
                  disabled={disabled}
                  title="Завершить продолжение и снять выделение линии (Enter)"
                  onClick={onSelectedSave}
                >
                  Завершить
                </button>
                <button
                  type="button"
                  className="button"
                  disabled={disabled}
                  title="Выйти только из продолжения к карточке выделенной линии; новые точки остаются (Esc)"
                  onClick={onSelectedExitContinuation}
                >
                  Выйти из продолжения
                </button>
              </div>
              <p className="hint">
                ЛКМ — поставить точку на Z = 0 (не ближе 10 px к активному концу). Backspace удаляет
                только добавленные в этом продолжении точки (исходные не трогает). Enter или
                «Завершить» — закончить и снять выделение. Первый Esc или «Выйти из продолжения» —
                вернуться к карточке выделенной линии (все поставленные точки остаются), повторный
                Esc снимает выделение. Цвет и удаление в режиме продолжения скрыты. Камера: ПКМ,
                СКМ, колесо, WASD/Q/E + Shift, T — прозрачность растров.
              </p>
            </div>
          )}

          {selectedLine !== null && selectedLine.continuation === null && (
            <div className="structural-selected-card">
              <h3 className="structural-selected-title">
                Выбранная линия №{selectedLine.index + 1}
              </h3>
              {selectedLine.embedded && (
                <p className="embedded-banner">Встроена в поверхность — редактирование недоступно</p>
              )}
              <div className="structural-color-row">
                <label className="structural-color-label">
                  <span>Цвет линии</span>
                  <input
                    type="color"
                    value={selectedLine.color}
                    disabled={disabled || hidden || selectedLine.embedded}
                    onChange={(event) => onSelectedColorChange(event.target.value)}
                  />
                </label>
                <span className="layer-meta">Точек: {selectedLine.point_count}</span>
              </div>
              <div className="raster-card-actions">
                <button
                  type="button"
                  className="button"
                  disabled={disabled}
                  title="Завершить редактирование и снять выделение линии (Enter)"
                  onClick={onSelectedSave}
                >
                  Сохранить
                </button>
                <button
                  type="button"
                  className="button"
                  disabled={disabled || selectedLine.embedded || !selectedLine.can_delete_vertex}
                  title={
                    selectedLine.embedded
                      ? "Линия встроена в поверхность — удаление вершин заблокировано"
                      : selectedLine.selected_vertex === null
                        ? "Сначала кликните по вершине линии на сцене (Del)"
                        : selectedLine.point_count <= 2
                          ? "У линии должно остаться не меньше 2 точек"
                          : "Удалить выбранную вершину (Del)"
                  }
                  onClick={onSelectedDeleteVertex}
                >
                  Удалить вершину
                </button>
                <button
                  type="button"
                  className="button button-danger"
                  disabled={disabled || selectedLine.embedded}
                  title={
                    selectedLine.embedded
                      ? "Линия встроена в поверхность — удаление заблокировано"
                      : "Удалить всю эту линию из сцены (откатывается через Ctrl+Z)"
                  }
                  onClick={onSelectedDeleteLine}
                >
                  Удалить
                </button>
              </div>
              <div className="raster-card-actions">
                <button
                  type="button"
                  className="button"
                  disabled={disabled || hidden || selectedLine.embedded}
                  title={
                    selectedLine.embedded
                      ? "Линия встроена в поверхность — продолжение заблокировано"
                      : "Продолжить рисование от первой точки линии"
                  }
                  onClick={() => onSelectedStartContinuation(true)}
                >
                  Продолжить от начала
                </button>
                <button
                  type="button"
                  className="button"
                  disabled={disabled || hidden || selectedLine.embedded}
                  title={
                    selectedLine.embedded
                      ? "Линия встроена в поверхность — продолжение заблокировано"
                      : "Продолжить рисование от последней точки линии"
                  }
                  onClick={() => onSelectedStartContinuation(false)}
                >
                  Продолжить от конца
                </button>
              </div>
              {selectedLine.embedded ? (
                <p className="hint">
                  Линия входит в сетку построенной поверхности: точки, форма, цвет и удаление закреплены
                  за сеткой. Снимок линии отдельно от сетки меняется только вместе с обновлением сетки.
                  Enter, Esc или «Сохранить» — снять выделение. Новые линии, нарисованные после
                  построения, редактируются свободно до следующего «Перестроить поверхность».
                </p>
              ) : (
                <p className="hint">
                  Правки применяются сразу. Тяните квадратик — двигается вершина, тяните за отрезок —
                  двигается вся линия. Клик по вершине выбирает её: Del — удалить вершину. Insert у
                  середины отрезка вставляет вершину, а у первой/последней точки включает продолжение
                  от этого конца. Enter или «Сохранить» — закрыть линию (снять выделение). Esc —
                  отменить текущее перетаскивание, а вне перетаскивания — снять выделение. «Удалить»
                  удаляет всю линию. Ctrl+Z / Ctrl+Y — отмена и повтор. Камера: ПКМ, СКМ, колесо,
                  WASD/Q/E + Shift.
                </p>
              )}
            </div>
          )}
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
            черновик целиком без записи в историю («Удалить» в панели при рисовании — то же самое). Камера:
            ПКМ — обзор, СКМ — сдвиг, колесо — зум, WASD/Q/E + Shift — движение, T — полупрозрачность растров.
          </p>
        </>
      )}
    </div>
  );
}
