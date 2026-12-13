// Composer UI for Hubchat's "Options" attachment (Hubchat 1.8.0, Decision 1A):
// - Desktop / Web: inline collapsible card right above the message box (0 options
//   sends a plain free-response question immediately; 2-10 options builds a card).
// - Android: compact chip in the attachment strip (1 tap for a 0-option plain
//   question), opening a keyboard-friendly dialog sheet to edit 2-10 options.
import { useEffect, useRef, type ClipboardEvent, type KeyboardEvent } from "react";
import type { DraftQuestion } from "../api";
import {
  MAX_OPTION_CHARS,
  MAX_OPTIONS,
  optionCharCount,
  sanitizeOptionInput,
  splitPastedOptions,
  type OptionsValidation,
} from "../lib/optionsDraft";
import { Icon } from "../lib/icons";
import { useBackCloses } from "./HubHelp";
import { Switch } from "./ui";

export interface OptionsChipProps {
  draft: DraftQuestion;
  validation: OptionsValidation;
  platform: "desktop" | "android";
  disabled?: boolean;
  onOpen: () => void;
  onRemove: () => void;
}

/** Compact attachment chip shown in `.attrow` on Android (always) and Desktop (when collapsed). */
export function OptionsChip({ draft, validation, platform, disabled, onOpen, onRemove }: OptionsChipProps) {
  const count = validation.filledCount;
  const invalid = !validation.valid;
  const label =
    count === 0
      ? "Question · Open"
      : count === 1
        ? "Question · 1 option (needs 2+)"
        : `Question · ${count} options${draft.multiple ? " · Multiple" : ""}`;
  const tip =
    count === 0
      ? "Open question (recipient answers in their own words)"
      : validation.error ?? label;
  return (
    <span className={"attchip opt-chip" + (invalid ? " bad" : "")} title={tip} data-options-chip="1">
      <button
        type="button"
        className="opt-chip-main"
        disabled={disabled}
        onClick={onOpen}
        aria-label={count === 0 ? "Edit open question options" : "Edit " + label}
      >
        <Icon name="ballot" />
        <span className="ell">{label}</span>
      </button>
      {platform === "android" && count === 0 ? (
        <button type="button" className="link opt-chip-act" disabled={disabled} onClick={onOpen}>
          Add options
        </button>
      ) : (
        <button
          type="button"
          className="icon-btn"
          title="Edit options"
          aria-label="Edit options"
          disabled={disabled}
          onClick={onOpen}
        >
          <Icon name="edit" />
        </button>
      )}
      <button
        type="button"
        className="icon-btn"
        title="Remove question options"
        aria-label="Remove question options"
        disabled={disabled}
        onClick={onRemove}
      >
        <Icon name="close" />
      </button>
    </span>
  );
}

interface EditorProps {
  draft: DraftQuestion;
  validation: OptionsValidation;
  platform: "desktop" | "android";
  disabled?: boolean;
  focusSeq: number;
  onChange: (next: DraftQuestion) => void;
  onRemove: () => void;
  onClose: () => void;
  onFocusComposer: () => void;
}

function OptionsRows({
  draft,
  validation,
  disabled,
  focusSeq,
  onChange,
  onClose,
  onFocusComposer,
}: Omit<EditorProps, "platform" | "onRemove">) {
  const inputRefs = useRef<(HTMLInputElement | null)[]>([]);
  const pendingFocus = useRef<number | null>(null);

  // Uniform row list: existing draft rows plus one trailing empty "Add option" slot while < MAX_OPTIONS.
  // Keeping the trailing slot at index `draft.options.length` avoids unmounting an input on its first keystroke.
  const hasTrailing = draft.options.length < MAX_OPTIONS;
  const rows = hasTrailing ? [...draft.options, ""] : draft.options;

  useEffect(() => {
    if (focusSeq <= 0) return;
    const targetIdx = Math.min(draft.options.length, rows.length - 1);
    inputRefs.current[targetIdx]?.focus();
  }, [focusSeq]);

  useEffect(() => {
    if (pendingFocus.current === null) return;
    const idx = pendingFocus.current;
    pendingFocus.current = null;
    const el = inputRefs.current[idx];
    if (el) {
      el.focus();
      try {
        el.setSelectionRange(el.value.length, el.value.length);
      } catch {}
    }
  });

  const updateRow = (idx: number, raw: string) => {
    const clean = sanitizeOptionInput(raw);
    const next = [...draft.options];
    if (idx === next.length) {
      if (!clean) return;
      next.push(clean);
    } else {
      next[idx] = clean;
      // Drop trailing empty rows beyond the active cursor so clearing the last row cleans up naturally.
      while (next.length > idx + 1 && !next[next.length - 1].trim()) {
        next.pop();
      }
      if (idx === next.length - 1 && !clean) {
        next.pop();
      }
    }
    onChange({ ...draft, options: next.slice(0, MAX_OPTIONS) });
  };

  const removeRow = (idx: number) => {
    const next = draft.options.filter((_, i) => i !== idx);
    onChange({ ...draft, options: next });
    pendingFocus.current = Math.max(0, Math.min(idx - 1, next.length));
  };

  const moveRow = (idx: number, dir: -1 | 1) => {
    const target = idx + dir;
    if (target < 0 || target >= draft.options.length) return;
    const next = [...draft.options];
    [next[idx], next[target]] = [next[target], next[idx]];
    onChange({ ...draft, options: next });
    pendingFocus.current = target;
  };

  const handleKeyDown = (idx: number, e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return;
    const isTrailing = hasTrailing && idx === draft.options.length;
    if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      if (isTrailing || !rows[idx].trim()) {
        onFocusComposer();
      } else if (idx + 1 < rows.length) {
        inputRefs.current[idx + 1]?.focus();
      } else {
        onFocusComposer();
      }
      return;
    }
    if (e.key === "Backspace" && !isTrailing && draft.options[idx] === "") {
      e.preventDefault();
      removeRow(idx);
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      onFocusComposer();
    }
  };

  const handlePaste = (idx: number, e: ClipboardEvent<HTMLInputElement>) => {
    const raw = e.clipboardData?.getData("text/plain") ?? "";
    if (!/[\r\n]/.test(raw)) return;
    const parts = splitPastedOptions(raw);
    if (parts.length <= 1) return;
    e.preventDefault();
    const next = [...draft.options];
    if (idx < next.length && !next[idx].trim()) {
      next.splice(idx, 1);
    }
    const insertAt = Math.min(idx, next.length);
    const room = Math.max(0, MAX_OPTIONS - next.length);
    if (room === 0) return;
    const inserted = parts.slice(0, room);
    next.splice(insertAt, 0, ...inserted);
    onChange({ ...draft, options: next.slice(0, MAX_OPTIONS) });
    pendingFocus.current = Math.min(insertAt + inserted.length, MAX_OPTIONS - 1);
  };

  const showGeneralErr = validation.error && Object.keys(validation.rowErrors).length === 0;

  return (
    <>
      <div className="opt-rows">
        {rows.map((val, i) => {
          const isTrailing = hasTrailing && i === draft.options.length;
          const rowErr = !isTrailing ? validation.rowErrors[i] : undefined;
          const cnt = optionCharCount(val.trim());
          const placeholder =
            isTrailing && draft.options.length === 0
              ? "Add a preset option… (optional, 2–10 choices)"
              : isTrailing
                ? "Add another option…"
                : `Option ${i + 1}`;
          return (
            <div className="opt-row" key={i}>
              <div className="opt-row-main">
                <span className="opt-num">{isTrailing ? "+" : `${i + 1}.`}</span>
                <input
                  ref={(el) => {
                    inputRefs.current[i] = el;
                  }}
                  type="text"
                  className={"input opt-in" + (rowErr ? " bad" : "")}
                  dir="auto"
                  value={val}
                  placeholder={placeholder}
                  aria-label={isTrailing ? "Add option" : `Option ${i + 1}`}
                  disabled={disabled}
                  onChange={(e) => updateRow(i, e.target.value)}
                  onKeyDown={(e) => handleKeyDown(i, e)}
                  onPaste={(e) => handlePaste(i, e)}
                />
                {!isTrailing && cnt >= 80 ? (
                  <span className={"opt-cnt" + (cnt > MAX_OPTION_CHARS ? " bad" : "")}>
                    {cnt}/{MAX_OPTION_CHARS}
                  </span>
                ) : null}
                {!isTrailing ? (
                  <span className="opt-acts">
                    <button
                      type="button"
                      className="icon-btn"
                      title="Move option up"
                      aria-label={`Move option ${i + 1} up`}
                      disabled={disabled || i === 0}
                      onClick={() => moveRow(i, -1)}
                    >
                      <Icon name="expand_less" />
                    </button>
                    <button
                      type="button"
                      className="icon-btn"
                      title="Move option down"
                      aria-label={`Move option ${i + 1} down`}
                      disabled={disabled || i >= draft.options.length - 1}
                      onClick={() => moveRow(i, 1)}
                    >
                      <Icon name="expand_more" />
                    </button>
                    <button
                      type="button"
                      className="icon-btn"
                      title="Remove option"
                      aria-label={`Remove option ${i + 1}`}
                      disabled={disabled}
                      onClick={() => removeRow(i)}
                    >
                      <Icon name="close" />
                    </button>
                  </span>
                ) : null}
              </div>
              {rowErr ? (
                <div className="help bad opt-row-err" role="alert">
                  {rowErr}
                </div>
              ) : null}
            </div>
          );
        })}
      </div>
      {showGeneralErr ? (
        <div className="help bad" role="alert">
          {validation.error}
        </div>
      ) : validation.filledCount === 0 ? (
        <div className="help">Open question — recipient answers in their own words.</div>
      ) : null}
    </>
  );
}

/** Inline expanded Options card (Desktop / Web) or modal sheet (Android). */
export function OptionsEditor({
  draft,
  validation,
  platform,
  disabled,
  focusSeq,
  onChange,
  onRemove,
  onClose,
  onFocusComposer,
}: EditorProps) {
  useBackCloses(platform === "android", () => {
    if (!disabled) onClose();
  });

  if (platform === "android") {
    return (
      <>
        <div className="sheet-scrim" onClick={() => { if (!disabled) onClose(); }} />
        <div className="dialog opt-dialog" role="dialog" aria-modal="true" aria-labelledby="opt-dialog-title">
          <div className="opt-dialog-head">
            <h4 id="opt-dialog-title">Question options</h4>
            <button
              type="button"
              className="icon-btn"
              title="Close"
              aria-label="Close question options"
              disabled={disabled}
              onClick={onClose}
            >
              <Icon name="close" />
            </button>
          </div>
          <OptionsRows
            draft={draft}
            validation={validation}
            disabled={disabled}
            focusSeq={focusSeq}
            onChange={onChange}
            onClose={onClose}
            onFocusComposer={onFocusComposer}
          />
          {validation.filledCount >= 2 ? (
            <div className="opt-multi-row">
              <span>Allow multiple choices</span>
              <Switch
                on={draft.multiple}
                disabled={disabled}
                label="Allow multiple choices"
                onChange={(v) => onChange({ ...draft, multiple: v })}
              />
            </div>
          ) : null}
          <div className="opt-dialog-acts">
            <button type="button" className="btn ghost" disabled={disabled} onClick={onRemove}>
              Remove question
            </button>
            <span className="tpic-spacer" />
            <button type="button" className="btn primary" disabled={disabled} onClick={onClose}>
              Done
            </button>
          </div>
        </div>
      </>
    );
  }

  return (
    <div className="opt-card" data-options-card="1">
      <div className="opt-head">
        <span className="kchip kc-q">Question</span>
        <span className="opt-summary">
          {validation.filledCount === 0
            ? "Open question (no preset options)"
            : `${validation.filledCount} of ${MAX_OPTIONS} options`}
        </span>
        {validation.filledCount >= 2 ? (
          <span className="opt-multi">
            <span>Allow multiple</span>
            <Switch
              on={draft.multiple}
              disabled={disabled}
              label="Allow multiple choices"
              onChange={(v) => onChange({ ...draft, multiple: v })}
            />
          </span>
        ) : (
          <span className="tpic-spacer" />
        )}
        <button
          type="button"
          className="icon-btn"
          title="Collapse options"
          aria-label="Collapse options"
          disabled={disabled}
          onClick={onClose}
        >
          <Icon name="expand_more" />
        </button>
        <button
          type="button"
          className="icon-btn"
          title="Remove question"
          aria-label="Remove question"
          disabled={disabled}
          onClick={onRemove}
        >
          <Icon name="close" />
        </button>
      </div>
      <OptionsRows
        draft={draft}
        validation={validation}
        disabled={disabled}
        focusSeq={focusSeq}
        onChange={onChange}
        onClose={onClose}
        onFocusComposer={onFocusComposer}
      />
    </div>
  );
}
