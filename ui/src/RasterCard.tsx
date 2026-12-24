import { useState } from "react";
import type { RasterEditKind, RasterLayerDto } from "./types";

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
  /** Число строк в списке панели: первая строка — верхний слой на сцене. */
  layerCount: number;
  selected: boolean;
  disabled: boolean;
  /** Какой инструмент сейчас активен именно на этом слое (по снимку движка). */
  activeKind: RasterEditKind | null;
  toolsDisabled: boolean;
  onSelect: (layer: RasterLayerDto) => void;
  onVisibilityChange: (index: number, visible: boolean) => void;
  onEditModeChange: (kind: RasterEditKind, index: number, enabled: boolean) => void;
  onMoveOrder: (index: number, up: boolean) => void;
};

export default function RasterCard({
  layer,
  rowNumber,
  layerCount,
  selected,
  disabled,
  activeKind,
  toolsDisabled,
  onSelect,
  onVisibilityChange,
  onEditModeChange,
  onMoveOrder,
}: RasterCardProps) {
  const [expanded, setExpanded] = useState(false);
  const centerX = (layer.bounds.min_x + layer.bounds.max_x) * 0.5;
  const centerY = (layer.bounds.min_y + layer.bounds.max_y) * 0.5;

  const hint =
    activeKind === "move"
      ? "Перемещение: зажмите левую кнопку на картинке этого растра и тяните по XY. Esc или повторное нажатие кнопки — выход из режима."
      : activeKind === "rotate"
        ? "Поворот: зажмите левую кнопку на картинке и тяните вверх (против часовой) или вниз (по часовой); вся высота окна — 45°. Отпускание фиксирует угол, Esc откатывает жест и выходит."
        : activeKind === "scale"
          ? "Масштаб: зажмите левую кнопку на картинке и тяните вверх (увеличение) или вниз (уменьшение); вся высота окна — 50% размера. Отпускание фиксирует размер, Esc откатывает жест и выходит."
          : "Инструменты работают в окне сцены левой кнопкой мыши за картинку растра и недоступны, когда растр или общий слой растров скрыт.";

  return (
    <li
      className={
        selected || activeKind !== null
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
              className={activeKind === "move" ? "button button-active" : "button"}
              disabled={toolsDisabled}
              onClick={() => onEditModeChange("move", layer.index, activeKind !== "move")}
            >
              Перемещение
            </button>
            <button
              type="button"
              className={activeKind === "rotate" ? "button button-active" : "button"}
              disabled={toolsDisabled}
              onClick={() => onEditModeChange("rotate", layer.index, activeKind !== "rotate")}
            >
              Поворот
            </button>
            <button
              type="button"
              className={activeKind === "scale" ? "button button-active" : "button"}
              disabled={toolsDisabled}
              onClick={() => onEditModeChange("scale", layer.index, activeKind !== "scale")}
            >
              Масштаб
            </button>
          </div>
          <div className="raster-card-order">
            <span className="layer-meta">Порядок на сцене:</span>
            <button
              type="button"
              className="button"
              title="Поднять растр выше на сцене и вверх по списку панели"
              aria-label={`Поднять растр «${layer.name}» выше`}
              disabled={disabled || rowNumber === 1}
              onClick={() => onMoveOrder(layer.index, true)}
            >
              ↑
            </button>
            <button
              type="button"
              className="button"
              title="Опустить растр ниже на сцене и вниз по списку панели"
              aria-label={`Опустить растр «${layer.name}» ниже`}
              disabled={disabled || rowNumber === layerCount}
              onClick={() => onMoveOrder(layer.index, false)}
            >
              ↓
            </button>
          </div>
          <p className="hint">{hint}</p>
        </div>
      )}
    </li>
  );
}
