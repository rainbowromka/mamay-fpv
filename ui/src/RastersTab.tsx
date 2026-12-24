import type { RasterLayerDto } from "./types";

function layerSize(layer: RasterLayerDto): string {
  const width = Math.round(layer.bounds.max_x - layer.bounds.min_x);
  const height = Math.round(layer.bounds.max_y - layer.bounds.min_y);
  return `${width} × ${height} м`;
}

type RastersTabProps = {
  layers: RasterLayerDto[];
  selected: number | null;
  busy: boolean;
  engineReady: boolean;
  actionMessage: string | null;
  onImport: () => void;
  onSelect: (layer: RasterLayerDto) => void;
  onDelete: (index: number) => void;
};

export default function RastersTab({
  layers,
  selected,
  busy,
  engineReady,
  actionMessage,
  onImport,
  onSelect,
  onDelete,
}: RastersTabProps) {
  return (
    <section className="rasters">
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
            <li key={layer.index}>
              <button
                className={layer.index === selected ? "layer layer-selected" : "layer"}
                disabled={busy}
                onClick={() => onSelect(layer)}
              >
                <span className="layer-name">
                  {layer.index + 1}. {layer.name}
                </span>
                <span className="layer-meta">
                  {layerSize(layer)} · непрозрачность {layer.opacity.toFixed(2)}
                </span>
                <span className="layer-path">{layer.path}</span>
              </button>
            </li>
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
        Горячие клавиши окна сцены: I — импорт, PageUp/PageDown — выбор, Delete — удаление.
      </p>
    </section>
  );
}
