import { useState } from "react";
import type { RasterLayerDto } from "./types";

function layerSize(layer: RasterLayerDto): string {
  const width = Math.round(layer.bounds.max_x - layer.bounds.min_x);
  const height = Math.round(layer.bounds.max_y - layer.bounds.min_y);
  return `${width} × ${height} м`;
}

function formatCoord(value: number): string {
  return Math.round(value).toString();
}

function formatAngle(rotation: number): string {
  const normalized = ((rotation % 360) + 360) % 360;
  return `${Math.round(normalized) % 360}°`;
}

type RasterCardProps = {
  layer: RasterLayerDto;
  /** Порядковый номер строки в списке панели (с 1), не индекс документа. */
  rowNumber: number;
  selected: boolean;
  disabled: boolean;
  moveActive: boolean;
  moveDisabled: boolean;
  onSelect: (layer: RasterLayerDto) => void;
  onVisibilityChange: (index: number, visible: boolean) => void;
  onMoveModeChange: (index: number, enabled: boolean) => void;
};

export default function RasterCard({
  layer,
  rowNumber,
  selected,
  disabled,
  moveActive,
  moveDisabled,
  onSelect,
  onVisibilityChange,
  onMoveModeChange,
}: RasterCardProps) {
  const [expanded, setExpanded] = useState(false);
  const centerX = (layer.bounds.min_x + layer.bounds.max_x) * 0.5;
  const centerY = (layer.bounds.min_y + layer.bounds.max_y) * 0.5;

  return (
    <li
      className={
        selected || moveActive
          ? "raster-card raster-card-selected"
          : "raster-card"
      }
    >
      <div className="raster-card-row">
        <label className="raster-card-check" title="Показывать этот растр">
          <input
            type="checkbox"
            checked={layer.visible}
            disabled={disabled}
            aria-label={`Показывать растр «${layer.name}»`}
            onChange={(event) => onVisibilityChange(layer.index, event.target.checked)}
          />
        </label>
        <button
          type="button"
          className="layer raster-card-toggle"
          aria-expanded={expanded}
          onClick={() => setExpanded((value) => !value)}
        >
          <span className="layer-name">
            <span className="layer-arrow" aria-hidden="true">
              {expanded ? "▾" : "▸"}
            </span>
            {rowNumber}. {layer.name}
          </span>
          <span className="layer-meta">
            {layerSize(layer)} · непрозрачность {layer.opacity.toFixed(2)} · поворот{" "}
            {formatAngle(layer.rotation)}
          </span>
        </button>
        <button
          type="button"
          className="button layer-select-button"
          disabled={disabled || selected}
          onClick={() => onSelect(layer)}
        >
          {selected ? "Выбран" : "Выбрать"}
        </button>
      </div>

      {expanded && (
        <div className="raster-card-body">
          <p className="layer-path">Файл: {layer.path}</p>
          <p className="layer-meta">
            Границы XY: X {formatCoord(layer.bounds.min_x)}…{formatCoord(layer.bounds.max_x)} м, Y{" "}
            {formatCoord(layer.bounds.min_y)}…{formatCoord(layer.bounds.max_y)} м
          </p>
          <p className="layer-meta">
            Центр: ({formatCoord(centerX)}, {formatCoord(centerY)}) м · угол:{" "}
            {formatAngle(layer.rotation)} · видимость: {layer.visible ? "включена" : "скрыт"}
          </p>
          <div className="raster-card-actions">
            <button
              type="button"
              className={moveActive ? "button button-active" : "button"}
              disabled={moveDisabled}
              onClick={() => onMoveModeChange(layer.index, !moveActive)}
            >
              Перемещение
            </button>
          </div>
          <p className="hint">
            {moveActive
              ? "Режим включён: зажмите левую кнопку на картинке этого растра в окне сцены и тяните в стороны. Esc или повторное нажатие кнопки — выход из режима."
              : "Перемещение двигает растр левой кнопкой мыши только по XY, захват — за картинку растра. Кнопка недоступна для скрытого растра."}
          </p>
        </div>
      )}
    </li>
  );
}
