import RasterCard from "./RasterCard";
import type { RasterLayerDto } from "./types";

type RastersTabProps = {
  showRasters: boolean;
  layers: RasterLayerDto[];
  selected: number | null;
  busy: boolean;
  engineReady: boolean;
  actionMessage: string | null;
  onShowRastersChange: (visible: boolean) => void;
  onImport: () => void;
  onSelect: (layer: RasterLayerDto) => void;
  onDelete: (index: number) => void;
  onLayerVisibilityChange: (index: number, visible: boolean) => void;
};

export default function RastersTab({
  showRasters,
  layers,
  selected,
  busy,
  engineReady,
  actionMessage,
  onShowRastersChange,
  onImport,
  onSelect,
  onDelete,
  onLayerVisibilityChange,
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
        список и их индивидуальные галочки.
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
          {layers.map((layer) => (
            <RasterCard
              key={layer.index}
              layer={layer}
              selected={layer.index === selected}
              disabled={busy}
              onSelect={onSelect}
              onVisibilityChange={onLayerVisibilityChange}
            />
          ))}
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
        Нажатие на строку слоя раскрывает карточку. Горячие клавиши окна сцены: I — импорт,
        PageUp/PageDown — выбор, Delete — удаление.
      </p>
    </section>
  );
}
