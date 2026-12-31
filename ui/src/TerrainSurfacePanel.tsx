import { useEffect, useState } from "react";

type TerrainSurfacePanelProps = {
  showSurface: boolean;
  showWireframe: boolean;
  surfaceAboveRasters: boolean;
  surfaceOpacity: number;
  surfaceGridStep: number;
  surfaceBuilt: boolean;
  surfaceDirty: boolean;
  vertexCount: number;
  triangleCount: number;
  disabled: boolean;
  onSurfaceChange: (visible: boolean) => void;
  onWireframeChange: (visible: boolean) => void;
  onAboveRastersChange: (above: boolean) => void;
  onOpacityChange: (opacity: number) => void;
  onStepChange: (stepText: string) => void;
  onBuild: () => void;
};

const STEP_PRESETS = [100, 50, 25];

export default function TerrainSurfacePanel({
  showSurface,
  showWireframe,
  surfaceAboveRasters,
  surfaceOpacity,
  surfaceGridStep,
  surfaceBuilt,
  surfaceDirty,
  vertexCount,
  triangleCount,
  disabled,
  onSurfaceChange,
  onWireframeChange,
  onAboveRastersChange,
  onOpacityChange,
  onStepChange,
  onBuild,
}: TerrainSurfacePanelProps) {
  const [stepInput, setStepInput] = useState(String(surfaceGridStep));

  useEffect(() => {
    setStepInput(String(surfaceGridStep));
  }, [surfaceGridStep]);

  const lastWireframeOnly = showWireframe && !showSurface;
  const lastSurfaceOnly = showSurface && !showWireframe;
  const opacityPercent = Math.round(surfaceOpacity * 100);

  const applyStepInput = () => {
    if (stepInput.trim() !== String(surfaceGridStep)) {
      onStepChange(stepInput);
    }
  };

  return (
    <div className="scene-block terrain-surface-panel">
      <h2 className="group-block-title">Поверхность рельефа</h2>

      <label
        className="checkbox-row"
        title={lastWireframeOnly ? "Нельзя снять: хотя бы одна из галочек «Сетка» или «Поверхность» должна быть включена" : "Показать каркас рёбер треугольной сетки поверх растров"}
      >
        <input
          type="checkbox"
          checked={showWireframe}
          disabled={disabled || lastWireframeOnly}
          onChange={(event) => onWireframeChange(event.target.checked)}
        />
        <span>Сетка</span>
      </label>
      <p className="hint">
        Каркас треугольников всегда рисуется поверх растров. Сетка появляется после нажатия кнопки построения ниже.
      </p>

      <div className="surface-fill-row">
        <label
          className="checkbox-row"
          title={lastSurfaceOnly ? "Нельзя снять: хотя бы одна из галочек «Сетка» или «Поверхность» должна быть включена" : "Белая заливка поверхности"}
        >
          <input
            type="checkbox"
            checked={showSurface}
            disabled={disabled || lastSurfaceOnly}
            onChange={(event) => onSurfaceChange(event.target.checked)}
          />
          <span>Поверхность</span>
        </label>
        <label
          className="checkbox-row surface-above-label"
          title="Рисовать заливку поверхности поверх слоя растров (по умолчанию — под растрами)"
        >
          <input
            type="checkbox"
            checked={surfaceAboveRasters}
            disabled={disabled || !showSurface}
            onChange={(event) => onAboveRastersChange(event.target.checked)}
          />
          <span>Поверх растров</span>
        </label>
      </div>

      <label className="raster-opacity-label surface-opacity-label">
        <span>Непрозрачность поверхности: {opacityPercent}%</span>
        <input
          type="range"
          min={0}
          max={100}
          step={1}
          value={opacityPercent}
          disabled={disabled || !showSurface}
          aria-label="Непрозрачность поверхности"
          onChange={(event) => onOpacityChange(Number(event.target.value) / 100)}
        />
      </label>

      <div className="surface-step-block">
        <span className="layer-meta">Шаг сетки, м (20–500, по умолчанию 50):</span>
        <div className="raster-card-actions">
          {STEP_PRESETS.map((preset) => (
            <button
              key={preset}
              type="button"
              className={`button${surfaceGridStep === preset ? " button-active" : ""}`}
              disabled={disabled}
              title={`Установить шаг ${preset} м и перестроить поверхность кнопкой ниже`}
              onClick={() => {
                setStepInput(String(preset));
                onStepChange(String(preset));
              }}
            >
              {preset} м
            </button>
          ))}
        </div>
        <div className="surface-step-input-row">
          <input
            type="text"
            className="text-input surface-step-input"
            value={stepInput}
            disabled={disabled}
            aria-label="Шаг сетки в метрах"
            onChange={(event) => setStepInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                applyStepInput();
              }
            }}
          />
          <button
            type="button"
            className="button"
            disabled={disabled}
            title="Применить введённый шаг (можно и нажать Enter в поле); сетка перестроится кнопкой ниже"
            onClick={applyStepInput}
          >
            Задать шаг
          </button>
        </div>
      </div>

      <div className="raster-card-actions">
        <button
          type="button"
          className="button"
          disabled={disabled}
          title="Построить триангуляцию сцены 4×4 км по границам и текущим структурным линиям (Ctrl+Z отменяет построение целиком)"
          onClick={onBuild}
        >
          {surfaceBuilt ? "Перестроить поверхность" : "Построить поверхность"}
        </button>
      </div>

      {surfaceBuilt && surfaceDirty && (
        <p className="surface-dirty-warning">
          Линии или шаг изменились после построения — перестройте поверхность, чтобы включить новые правки в сетку.
        </p>
      )}

      <p className="hint">
        {surfaceBuilt
          ? `Сетка построена: вершин ${vertexCount}, треугольников ${triangleCount}. Все структурные линии на момент построения встроены в сетку и заблокированы для отдельной правки; новые линии редактируются до следующего перестроения.`
          : "Сетка ещё не построена — рисуется прежняя плоская белая поверхность. Все текущие структурные линии при построении встраиваются в сетку."}
      </p>
    </div>
  );
}
