import { useState } from "react";

type GroupActionsPanelProps = {
  groupMoveEnabled: boolean;
  disabled: boolean;
  onGroupMoveEnabledChange: (enabled: boolean) => void;
};

export default function GroupActionsPanel({
  groupMoveEnabled,
  disabled,
  onGroupMoveEnabledChange,
}: GroupActionsPanelProps) {
  const [expanded, setExpanded] = useState(false);

  return (
    <div className="group-actions">
      <button
        type="button"
        className="group-actions-toggle"
        aria-expanded={expanded}
        onClick={() => setExpanded((value) => !value)}
      >
        <span>
          <span className="group-actions-chevron">{expanded ? "▾" : "▸"}</span>
          Общие действия с растрами
        </span>
        {groupMoveEnabled && !expanded && (
          <span className="group-actions-badge">сдвиг вкл.</span>
        )}
      </button>

      {expanded && (
        <div className="group-actions-body">
          <h3 className="group-block-title">Сдвиг всех</h3>
          <button
            type="button"
            className={groupMoveEnabled ? "button button-active" : "button"}
            aria-pressed={groupMoveEnabled}
            disabled={disabled}
            onClick={() => onGroupMoveEnabledChange(!groupMoveEnabled)}
          >
            Двигать все растры
          </button>
          <p className="hint">
            Включите режим и зажмите левую кнопку мыши в любой точке окна сцены
            (можно на пустом месте) — все растры сдвинутся вместе, включая скрытые
            галочкой. Размеры, углы и базисные линии на картинках не меняются.
            Esc во время перетаскивания откатывает текущий жест, Esc вне него
            выключает режим. С «Режимом привязки» и «Перемещением/Поворотом»
            отдельного растра не совместим (включается что-то одно).
          </p>
        </div>
      )}
    </div>
  );
}
