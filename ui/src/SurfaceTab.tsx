import StructuralLinesPanel from "./StructuralLinesPanel";
import type { SelectedStructuralLineDto, StructuralLineDraftDto } from "./types";

type SurfaceTabProps = {
  showSurface: boolean;
  showGrid: boolean;
  showStructuralLines: boolean;
  structuralLineDraft: StructuralLineDraftDto | null;
  selectedStructuralLine: SelectedStructuralLineDto | null;
  disabled: boolean;
  actionMessage: string | null;
  onSurfaceChange: (visible: boolean) => void;
  onGridChange: (visible: boolean) => void;
  onStructuralLinesShowChange: (visible: boolean) => void;
  onStructuralLineStart: () => void;
  onStructuralLineColorChange: (color: string) => void;
  onStructuralLineSave: () => void;
  onStructuralLineCancel: () => void;
  onSelectedStructuralLineColorChange: (color: string) => void;
  onSelectedStructuralLineSave: () => void;
  onSelectedStructuralVertexDelete: () => void;
  onSelectedStructuralLineDelete: () => void;
  onSelectedStructuralContinuationStart: (fromStart: boolean) => void;
  onSelectedStructuralContinuationExit: () => void;
};

export default function SurfaceTab({
  showSurface,
  showGrid,
  showStructuralLines,
  structuralLineDraft,
  selectedStructuralLine,
  disabled,
  actionMessage,
  onSurfaceChange,
  onGridChange,
  onStructuralLinesShowChange,
  onStructuralLineStart,
  onStructuralLineColorChange,
  onStructuralLineSave,
  onStructuralLineCancel,
  onSelectedStructuralLineColorChange,
  onSelectedStructuralLineSave,
  onSelectedStructuralVertexDelete,
  onSelectedStructuralLineDelete,
  onSelectedStructuralContinuationStart,
  onSelectedStructuralContinuationExit,
}: SurfaceTabProps) {
  return (
    <section className="surface-tab">
      <label className="checkbox-row">
        <input
          type="checkbox"
          checked={showSurface}
          disabled={disabled}
          onChange={(event) => onSurfaceChange(event.target.checked)}
        />
        <span>Показывать поверхность</span>
      </label>
      <p className="hint">
        Белая плоская поверхность сцены на высоте Z = 0. Отключение скрывает только отрисовку — геометрия сохраняется.
      </p>

      <label className="checkbox-row">
        <input
          type="checkbox"
          checked={showGrid}
          disabled={disabled}
          onChange={(event) => onGridChange(event.target.checked)}
        />
        <span>Показывать сетку</span>
      </label>
      <p className="hint">
        Координатная сетка и цветные оси на той же высоте Z = 0. Галочка поверхности на сетку не влияет.
      </p>

      <StructuralLinesPanel
        showStructuralLines={showStructuralLines}
        draft={structuralLineDraft}
        selectedLine={selectedStructuralLine}
        disabled={disabled}
        onShowChange={onStructuralLinesShowChange}
        onStart={onStructuralLineStart}
        onColorChange={onStructuralLineColorChange}
        onSave={onStructuralLineSave}
        onCancel={onStructuralLineCancel}
        onSelectedColorChange={onSelectedStructuralLineColorChange}
        onSelectedSave={onSelectedStructuralLineSave}
        onSelectedDeleteVertex={onSelectedStructuralVertexDelete}
        onSelectedDeleteLine={onSelectedStructuralLineDelete}
        onSelectedStartContinuation={onSelectedStructuralContinuationStart}
        onSelectedExitContinuation={onSelectedStructuralContinuationExit}
      />
      {actionMessage && <p className="action-message">{actionMessage}</p>}
    </section>
  );
}
