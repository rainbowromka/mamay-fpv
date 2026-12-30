type SceneTabProps = {
  scenePath: string | null;
  canUndo: boolean;
  canRedo: boolean;
  missingPaths: string[];
  disabled: boolean;
  actionMessage: string | null;
  onSave: (saveAs: boolean) => void;
  onLoad: () => void;
  onUndo: () => void;
  onRedo: () => void;
};

export default function SceneTab({
  scenePath,
  canUndo,
  canRedo,
  missingPaths,
  disabled,
  actionMessage,
  onSave,
  onLoad,
  onUndo,
  onRedo,
}: SceneTabProps) {
  return (
    <section className="scene-tab">
      <div className="scene-block">
        <h3 className="group-block-title">Файл сцены</h3>
        <p className="scene-path">
          {scenePath ? scenePath : "Сцена ещё не сохранена"}
        </p>
        <div className="scene-buttons">
          <button
            type="button"
            className="button"
            disabled={disabled}
            onClick={() => onSave(false)}
          >
            Сохранить
          </button>
          <button
            type="button"
            className="button"
            disabled={disabled}
            onClick={() => onSave(true)}
          >
            Сохранить как…
          </button>
          <button
            type="button"
            className="button"
            disabled={disabled}
            onClick={onLoad}
          >
            Загрузить сцену
          </button>
        </div>
        <p className="hint">
          Сохраняются слои (порядок, положение, поворот, прозрачность, видимость,
          базисные линии и их галочки) с относительными путями к картинкам и флаги
          поверхности, сетки и растров. Клавиши в окне сцены: Ctrl+S — сохранить в
          текущий файл, Ctrl+Shift+S — сохранить как…, Ctrl+O — загрузить сцену.
          При загрузке история отмены очищается, а режимы привязки и группового
          сдвига выключаются.
        </p>
      </div>

      {missingPaths.length > 0 && (
        <div className="scene-missing">
          <p className="scene-missing-title">
            Не найдены файлы картинок ({missingPaths.length})
          </p>
          <p className="hint">
            Слои не удалены и сохраняют свои параметры: на сцене на их месте рисуется
            плейсхолдер, в списке растров они помечены «Файл не найден». Восстановите
            картинки по указанным путям и перезагрузите сцену.
          </p>
          <ul className="scene-missing-list">
            {missingPaths.map((path) => (
              <li key={path}>{path}</li>
            ))}
          </ul>
        </div>
      )}

      <div className="scene-block">
        <h3 className="group-block-title">История операций</h3>
        <div className="scene-buttons">
          <button
            type="button"
            className="button"
            disabled={disabled || !canUndo}
            onClick={onUndo}
          >
            Отменить
          </button>
          <button
            type="button"
            className="button"
            disabled={disabled || !canRedo}
            onClick={onRedo}
          >
            Повторить
          </button>
        </div>
        <p className="hint">
          Клавиши в окне сцены: Ctrl+Z — отменить, Ctrl+Y или Ctrl+Shift+Z —
          повторить. В историю попадают: импорт и удаление слоя, перестановка в
          списке, перемещение/поворот растра, построение и перетаскивание точек
          базисной линии, групповой сдвиг и масштабирование всех растров. Один жест
          мыши — один шаг; отмена жеста по Esc шага не создаёт. Галочки видимости и
          ползунок прозрачности в историю не записываются.
        </p>
      </div>

      {actionMessage && <p className="action-message">{actionMessage}</p>}
    </section>
  );
}
