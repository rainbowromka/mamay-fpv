import StructuralLinesPanel from "./StructuralLinesPanel";
import TerrainSurfacePanel from "./TerrainSurfacePanel";
import type { SelectedStructuralLineDto, StructuralLineDraftDto } from "./types";

type SurfaceTabProps = {
  showSurface: boolean;
  showWireframe: boolean;
  surfaceAboveRasters: boolean;
  surfaceOpacity: number;
  surfaceGridStep: number;
  surfaceBuilt: boolean;
  surfaceDirty: boolean;
  surfaceVertexCount: number;
  surfaceTriangleCount: number;
  showGrid: boolean;
  showStructuralLines: boolean;
  structuralLineDraft: StructuralLineDraftDto | null;
  selectedStructuralLine: SelectedStructuralLineDto | null;
  disabled: boolean;
  actionMessage: string | null;
  onSurfaceChange: (visible: boolean) => void;
  onWireframeChange: (visible: boolean) => void;
  onAboveRastersChange: (above: boolean) => void;
  onSurfaceOpacityChange: (opacity: number) => void;
  onSurfaceGridStepChange: (stepText: string) => void;
  onTerrainBuild: () => void;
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
  showWireframe,
  surfaceAboveRasters,
  surfaceOpacity,
  surfaceGridStep,
  surfaceBuilt,
  surfaceDirty,
  surfaceVertexCount,
  surfaceTriangleCount,
  showGrid,
  showStructuralLines,
  structuralLineDraft,
  selectedStructuralLine,
  disabled,
  actionMessage,
  onSurfaceChange,
  onWireframeChange,
  onAboveRastersChange,
  onSurfaceOpacityChange,
  onSurfaceGridStepChange,
  onTerrainBuild,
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
      <TerrainSurfacePanel
        showSurface={showSurface}
        showWireframe={showWireframe}
        surfaceAboveRasters={surfaceAboveRasters}
        surfaceOpacity={surfaceOpacity}
        surfaceGridStep={surfaceGridStep}
        surfaceBuilt={surfaceBuilt}
        surfaceDirty={surfaceDirty}
        vertexCount={surfaceVertexCount}
        triangleCount={surfaceTriangleCount}
        disabled={disabled}
        onSurfaceChange={onSurfaceChange}
        onWireframeChange={onWireframeChange}
        onAboveRastersChange={onAboveRastersChange}
        onOpacityChange={onSurfaceOpacityChange}
        onStepChange={onSurfaceGridStepChange}
        onBuild={onTerrainBuild}
      />

      <label
        className="checkbox-row"
        title="Горизонтальная координатная сетка XY и цветные оси X, Y, Z на высоте Z = 0"
      >
        <input
          type="checkbox"
          checked={showGrid}
          disabled={disabled}
          onChange={(event) => onGridChange(event.target.checked)}
        />
        <span>Координатная сетка</span>
      </label>
      <p className="hint">
        Горизонтальные линии координатной сетки и оси, а не треугольная сетка рельефа. Не влияет на каркас «Сетка» выше.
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
