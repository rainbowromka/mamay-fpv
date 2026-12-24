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

type RasterCardProps = {
  layer: RasterLayerDto;
  selected: boolean;
  disabled: boolean;
  onSelect: (layer: RasterLayerDto) => void;
  onVisibilityChange: (index: number, visible: boolean) => void;
};

export default function RasterCard({
  layer,
  selected,
  disabled,
  onSelect,
  onVisibilityChange,
}: RasterCardProps) {
  const [expanded, setExpanded] = useState(false);

  return (
    <li className={selected ? "raster-card raster-card-selected" : "raster-card"}>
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
            {layer.index + 1}. {layer.name}
          </span>
          <span className="layer-meta">
            {layerSize(layer)} · непрозрачность {layer.opacity.toFixed(2)}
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
            {formatCoord(layer.bounds.min_y)}…{formatCoord(layer.bounds.max_y)} м · видимость:{" "}
            {layer.visible ? "включена" : "скрыт"}
          </p>
          <p className="hint">
            Инструменты перемещения, поворота, масштабирования и привязок появятся в задаче 2.10.
          </p>
        </div>
      )}
    </li>
  );
}
