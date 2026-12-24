type SurfaceTabProps = {
  showSurface: boolean;
  showGrid: boolean;
  disabled: boolean;
  actionMessage: string | null;
  onSurfaceChange: (visible: boolean) => void;
  onGridChange: (visible: boolean) => void;
};

export default function SurfaceTab({
  showSurface,
  showGrid,
  disabled,
  actionMessage,
  onSurfaceChange,
  onGridChange,
}: SurfaceTabProps) {
  return (
    <section className="surface-tab">
      <label className="checkbox-row">
        <input
          type="checkbox"
          checked={showSurface}
          disabled={disabled}
          onChange={(event) => onSurfaceChange(event.target.checked)}
        />
        <span>Показывать поверхность</span>
      </label>
      <p className="hint">
        Белая плоская поверхность сцены на высоте Z = 0. Отключение скрывает только отрисовку — геометрия сохраняется.
      </p>

      <label className="checkbox-row">
        <input
          type="checkbox"
          checked={showGrid}
          disabled={disabled}
          onChange={(event) => onGridChange(event.target.checked)}
        />
        <span>Показывать сетку</span>
      </label>
      <p className="hint">
        Координатная сетка и цветные оси на той же высоте Z = 0. Галочка поверхности на сетку не влияет.
      </p>
      {actionMessage && <p className="action-message">{actionMessage}</p>}
    </section>
  );
}
