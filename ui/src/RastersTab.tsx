import RasterCard from "./RasterCard";
import type { RasterEditKind, RasterEditModeDto, RasterLayerDto } from "./types";

type RastersTabProps = {
  showRasters: boolean;
  layers: RasterLayerDto[];
  selected: number | null;
  editMode: RasterEditModeDto | null;
  busy: boolean;
  engineReady: boolean;
  actionMessage: string | null;
  onShowRastersChange: (visible: boolean) => void;
  onImport: () => void;
  onSelect: (layer: RasterLayerDto) => void;
  onDelete: (index: number) => void;
  onLayerVisibilityChange: (index: number, visible: boolean) => void;
  onEditModeChange: (kind: RasterEditKind, index: number, enabled: boolean) => void;
  onMoveOrder: (index: number, up: boolean) => void;
};

export default function RastersTab({
  showRasters,
  layers,
  selected,
  editMode,
  busy,
  engineReady,
  actionMessage,
  onShowRastersChange,
  onImport,
  onSelect,
  onDelete,
  onLayerVisibilityChange,
  onEditModeChange,
  onMoveOrder,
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
        сцены: I — импорт, PageUp/PageDown — выбор, Delete — удаление.
      </p>
    </section>
  );
}
