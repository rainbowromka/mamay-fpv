import GroupActionsPanel from "./GroupActionsPanel";
import RasterCard from "./RasterCard";
import type {
  BaselinePlacementDto,
  GroupScaleDto,
  RasterEditKind,
  RasterEditModeDto,
  RasterLayerDto,
} from "./types";

type RastersTabProps = {
  showRasters: boolean;
  baselineModeEnabled: boolean;
  groupMoveEnabled: boolean;
  groupScale: GroupScaleDto | null;
  rasterOpacityEnabled: boolean;
  layers: RasterLayerDto[];
  selected: number | null;
  editMode: RasterEditModeDto | null;
  baselinePlacement: BaselinePlacementDto | null;
  busy: boolean;
  engineReady: boolean;
  actionMessage: string | null;
  onShowRastersChange: (visible: boolean) => void;
  onBaselineModeEnabledChange: (enabled: boolean) => void;
  onGroupMoveEnabledChange: (enabled: boolean) => void;
  onGroupScaleStart: () => void;
  onGroupScaleApply: (meters: string) => void;
  onBaselineOptionsChange: (index: number, scale: boolean, rotate: boolean) => void;
  onImport: () => void;
  onSelect: (layer: RasterLayerDto) => void;
  onDelete: (index: number) => void;
  onLayerVisibilityChange: (index: number, visible: boolean) => void;
  onEditModeChange: (kind: RasterEditKind, index: number, enabled: boolean) => void;
  onMoveOrder: (index: number, up: boolean) => void;
  onRasterOpacityEnabledChange: (enabled: boolean) => void;
  onLayerOpacityChange: (index: number, opacity: number) => void;
  onBaselinePlacementChange: (index: number, enabled: boolean) => void;
};

export default function RastersTab({
  showRasters,
  baselineModeEnabled,
  groupMoveEnabled,
  groupScale,
  rasterOpacityEnabled,
  layers,
  selected,
  editMode,
  baselinePlacement,
  busy,
  engineReady,
  actionMessage,
  onShowRastersChange,
  onBaselineModeEnabledChange,
  onGroupMoveEnabledChange,
  onGroupScaleStart,
  onGroupScaleApply,
  onBaselineOptionsChange,
  onImport,
  onSelect,
  onDelete,
  onLayerVisibilityChange,
  onEditModeChange,
  onMoveOrder,
  onRasterOpacityEnabledChange,
  onLayerOpacityChange,
  onBaselinePlacementChange,
}: RastersTabProps) {
  return (
    <section className="rasters">
      <label className="checkbox-row">
        <input
          type="checkbox"
          checked={showRasters}
          disabled={busy || !engineReady}
          onChange={(event) => onShowRastersChange(event.target.checked)}
        />
        <span>Показывать растры</span>
      </label>
      <p className="hint">
        Общая видимость всех растровых слоёв. Снятие галочки скрывает все растры сразу, но сохраняет
        список и их индивидуальные галочки. Сверху в списке — верхний растр на сцене.
      </p>

      <label className="checkbox-row">
        <input
          type="checkbox"
          checked={baselineModeEnabled}
          disabled={busy || !engineReady || !showRasters}
          onChange={(event) => onBaselineModeEnabledChange(event.target.checked)}
        />
        <span>Режим привязки</span>
      </label>
      <p className="hint">
        Показывает базисные линии и квадратики у растров с построенной линией. Тяните любой квадратик
        любого видимого растра: вторая точка стоит на месте, захваченная масштабирует и/или
        поворачивает растр (галочки в карточке). Выделение растра при этом не меняется. Esc во время
        перетаскивания откатывает жест, вне перетаскивания — выключает режим. С «Перемещением» и
        «Поворотом» режим не совместим (включается что-то одно).
      </p>

      <label className="checkbox-row">
        <input
          type="checkbox"
          checked={rasterOpacityEnabled}
          disabled={busy || !engineReady}
          onChange={(event) => onRasterOpacityEnabledChange(event.target.checked)}
        />
        <span>Режим полупрозрачности</span>
      </label>
      <p className="hint">
        По умолчанию выключен — все растры рисуются 100% непрозрачными. Ползунок «Прозрачность» в
        карточке растра включает режим автоматически. Клавиша T в окне сцены переключает режим,
        сохраняя значения ползунков.
      </p>

      <GroupActionsPanel
        groupMoveEnabled={groupMoveEnabled}
        groupScale={groupScale}
        disabled={busy || !engineReady}
        onGroupMoveEnabledChange={onGroupMoveEnabledChange}
        onGroupScaleStart={onGroupScaleStart}
        onGroupScaleApply={onGroupScaleApply}
      />

      <div className="rasters-header">
        <h2>Растровые слои</h2>
        <button
          className="button"
          disabled={busy || !engineReady}
          onClick={onImport}
        >
          Импортировать растр
        </button>
      </div>

      {layers.length === 0 ? (
        <p className="rasters-empty">
          Слоёв нет. Импортируйте PNG или JPG кнопкой выше или клавишей I в окне сцены.
        </p>
      ) : (
        <ul className="layer-list">
          {layers.map((layer, position) => {
            const activeKind =
              editMode && editMode.layer === layer.index ? editMode.kind : null;
            return (
              <RasterCard
                key={layer.index}
                layer={layer}
                rowNumber={position + 1}
                layerCount={layers.length}
                selected={layer.index === selected}
                disabled={busy}
                activeKind={activeKind}
                toolsDisabled={busy || !engineReady || !showRasters || !layer.visible}
                onSelect={onSelect}
                onVisibilityChange={onLayerVisibilityChange}
                onEditModeChange={onEditModeChange}
                onMoveOrder={onMoveOrder}
                opacityEnabled={rasterOpacityEnabled}
                onOpacityChange={onLayerOpacityChange}
                baselineStage={
                  baselinePlacement && baselinePlacement.layer === layer.index
                    ? baselinePlacement.stage
                    : null
                }
                onBaselinePlacementChange={onBaselinePlacementChange}
                baselineModeEnabled={baselineModeEnabled}
                onBaselineOptionsChange={onBaselineOptionsChange}
              />
            );
          })}
        </ul>
      )}

      <div className="rasters-footer">
        <button
          className="button button-danger"
          disabled={busy || selected === null}
          onClick={() => {
            if (selected !== null) onDelete(selected);
          }}
        >
          Удалить выбранный
        </button>
      </div>
      {actionMessage && <p className="action-message">{actionMessage}</p>}
      <p className="hint">
        Нажатие на строку слоя раскрывает карточку. Кнопки «↑» и «↓» внутри карточки меняют порядок
        наложения растра на сцене и в списке. Включайте «Перемещение» или «Поворот» и тяните растр
        левой кнопкой мыши за его картинку в окне сцены; Esc выключает режим. Горячие клавиши окна
        сцены: I — импорт, PageUp/PageDown — выбор, Delete — удаление, T — переключение режима
        полупрозрачности.
      </p>
    </section>
  );
}
