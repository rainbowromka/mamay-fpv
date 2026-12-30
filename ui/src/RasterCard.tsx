import { useState } from "react";
import type { BaselineStage, RasterEditKind, RasterLayerDto } from "./types";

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
  /** Включён ли общий режим полупрозрачности (по снимку движка). */
  opacityEnabled: boolean;
  onOpacityChange: (index: number, opacity: number) => void;
  /** Шаг постановки базисной линии на этом слое (`null` — постановка не идёт). */
  baselineStage: BaselineStage | null;
  onBaselinePlacementChange: (index: number, enabled: boolean) => void;
  /** Включён ли общий режим привязки на вкладке (по снимку движка). */
  baselineModeEnabled: boolean;
  onBaselineOptionsChange: (index: number, scale: boolean, rotate: boolean) => void;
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
  opacityEnabled,
  onOpacityChange,
  baselineStage,
  onBaselinePlacementChange,
  baselineModeEnabled,
  onBaselineOptionsChange,
}: RasterCardProps) {
  const [expanded, setExpanded] = useState(false);
  const centerX = (layer.bounds.min_x + layer.bounds.max_x) * 0.5;
  const centerY = (layer.bounds.min_y + layer.bounds.max_y) * 0.5;
  const transparencyPercent = Math.round((1 - layer.opacity) * 100);

  const hint =
    activeKind === "move"
      ? "Перемещение: зажмите левую кнопку на картинке этого растра и тяните по XY. Esc или повторное нажатие кнопки — выход из режима."
      : activeKind === "rotate"
        ? "Поворот: зажмите левую кнопку на картинке и тяните вверх (против часовой) или вниз (по часовой); вся высота окна — 45°. Отпускание фиксирует угол, Esc откатывает жест и выходит."
        : activeKind === "scale"
          ? "Масштаб: зажмите левую кнопку на картинке и тяните вверх (увеличение) или вниз (уменьшение); вся высота окна — 50% размера. Отпускание фиксирует размер, Esc откатывает жест и выходит."
          : "Инструменты работают в окне сцены левой кнопкой мыши за картинку растра и недоступны, когда растр или общий слой растров скрыт.";

  const baselineButtonLabel =
    baselineStage !== null
      ? "Отменить рисование линии"
      : layer.has_baseline
        ? "Нарисовать новую базисную линию"
        : "Привязать по двум точкам";

  const baselineHint =
    baselineStage === "point_a"
      ? "Нарисуйте опорную линию: кликните левой кнопкой по картинке этого растра в окне сцены — это будет первая точка. Пока держите кнопку, квадратик можно двигать. Esc — отмена."
      : baselineStage === "point_b"
        ? "Нарисуйте опорную линию: наведите на квадратик первой точки и тяните его, чтобы поправить положение, или кликните вне квадратика по картинке растра — появится вторая точка и линия между центрами квадратиков. Esc — отмена (во время перетаскивания — откат точки)."
        : layer.has_baseline
          ? baselineModeEnabled
            ? "Режим привязки включён: тяните в окне сцены любой из двух квадратиков этой линии — вторая точка стоит на месте, а захваченная масштабирует и/или поворачивает растр по галочкам ниже. T — полупрозрачность, Esc — откат жеста или выход из режима."
            : "Базисная линия построена и жёстко привязана к картинке. Чтобы двигать её точки на сцене, включите общую галочку «Режим привязки» на вкладке «Растры». Кнопка выше рисует новую линию заново."
          : "Опорная линия состоит из двух точек на картинке растра, жёстко привязанных к нему. Нажмите «Привязать по двум точкам» — общий режим привязки включится автоматически, и вы укажете первую и вторую точки в окне сцены.";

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
            {layer.image_missing && (
              <span className="layer-missing-badge" title={layer.path}>
                Файл не найден
              </span>
            )}
          </span>
          <span className="layer-meta">
            {layerSize(layer)} · прозрачность {transparencyPercent}% · поворот{" "}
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
          <div className="raster-opacity">
            <label className="raster-opacity-label">
              <span>Прозрачность: {transparencyPercent}%</span>
              <input
                type="range"
                min={0}
                max={100}
                step={1}
                value={transparencyPercent}
                disabled={disabled}
                aria-label={`Прозрачность растра «${layer.name}»`}
                onChange={(event) => {
                  const percent = Number(event.target.value);
                  onOpacityChange(layer.index, (100 - percent) / 100);
                }}
              />
            </label>
            <p className="hint">
              Режим полупрозрачности сейчас{" "}
              {opacityEnabled
                ? "включён — настройка прозрачности применяется"
                : "выключен — растр 100% непрозрачный, настройка сохранена"}
              . Ползунок включает режим автоматически. Клавиша T в окне сцены переключает режим без
              сброса прозрачности (удобно для совмещения контуров при перемещении).
            </p>
          </div>
          <div className="raster-opacity">
            <div className="raster-card-actions" style={{ marginTop: 0 }}>
              <button
                type="button"
                className={baselineStage !== null ? "button button-active" : "button"}
                disabled={baselineStage !== null ? disabled : toolsDisabled}
                onClick={() => onBaselinePlacementChange(layer.index, baselineStage === null)}
              >
                {baselineButtonLabel}
              </button>
            </div>
            {layer.has_baseline && baselineStage === null && (
              <div className="raster-card-order">
                <label className="raster-card-check">
                  <input
                    type="checkbox"
                    checked={layer.baseline_scale}
                    disabled={disabled}
                    aria-label={`Масштабировать растр «${layer.name}» при привязке`}
                    onChange={(event) =>
                      onBaselineOptionsChange(
                        layer.index,
                        event.target.checked,
                        layer.baseline_rotate
                      )
                    }
                  />
                  <span className="layer-meta">Масштабировать</span>
                </label>
                <label className="raster-card-check">
                  <input
                    type="checkbox"
                    checked={layer.baseline_rotate}
                    disabled={disabled}
                    aria-label={`Поворачивать растр «${layer.name}» при привязке`}
                    onChange={(event) =>
                      onBaselineOptionsChange(
                        layer.index,
                        layer.baseline_scale,
                        event.target.checked
                      )
                    }
                  />
                  <span className="layer-meta">Поворачивать</span>
                </label>
              </div>
            )}
            {layer.has_baseline &&
              baselineStage === null &&
              !layer.baseline_scale &&
              !layer.baseline_rotate && (
                <p className="hint">
                  Включите масштаб или поворот — при снятых обеих галочках точки линии не двигают растр.
                </p>
              )}
            <p className="hint">{baselineHint}</p>
          </div>
          <p className="hint">{hint}</p>
        </div>
      )}
    </li>
  );
}
