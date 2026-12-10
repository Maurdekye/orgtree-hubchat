// Shared searchable full emoji picker for Hubchat (Desktop popover; Android & narrow Web sheet).
// Layout mirrors Orgtree desktop's EmojiPicker: search input (focused on open), category tabs,
// Recently used first (up to 24), all 9 Unicode categories, live preview, and persistent skin tone.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import "../styles/flagfont.css";
import {
  applySkinTone,
  describeEmoji,
  EMOJI_CATEGORIES,
  getEmojiByChar,
  getEmojiEntries,
  SKIN_TONES,
  type EmojiCategoryId,
} from "../lib/emojiData";
import {
  clampFullPickerRect,
  loadRecentEmojis,
  loadSkinTone,
  saveSkinTone,
  searchEmojis,
  type AnchorRect,
} from "../lib/emojiPicker";
import { Icon, type IconName } from "../lib/icons";
import { usePlatform } from "./ui";

type TabId = "recent" | EmojiCategoryId;

const CAT_ICONS: Record<TabId, IconName> = {
  recent: "schedule",
  smileys: "mood",
  people: "person",
  animals: "pets",
  food: "restaurant",
  travel: "flight",
  activities: "sports_soccer",
  objects: "lightbulb",
  symbols: "thread",
  flags: "flag",
};

interface SectionData {
  id: TabId | "search";
  label: string;
  items: { emoji: string; name: string; key: string }[];
}

export function EmojiPicker({
  anchorRect,
  mine,
  onPick,
  onClose,
}: {
  anchorRect?: AnchorRect | null;
  mine: ReadonlySet<string>;
  onPick: (emoji: string) => void;
  onClose: () => void;
}) {
  const platform = usePlatform();
  const [narrow, setNarrow] = useState(() => (typeof window !== "undefined" ? window.innerWidth <= 540 : false));
  const asSheet = platform === "android" || narrow;

  const ref = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const sectionRefs = useRef<Record<string, HTMLElement | null>>({});

  const [query, setQuery] = useState("");
  const [tone, setTone] = useState<number>(() => loadSkinTone());
  const [recents] = useState<string[]>(() => loadRecentEmojis());
  const [activeTab, setActiveTab] = useState<TabId>(() => (loadRecentEmojis().length > 0 ? "recent" : "smileys"));
  const [preview, setPreview] = useState<{ emoji: string; name: string } | null>(null);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);

  const entries = useMemo(() => getEmojiEntries(), []);
  const byChar = useMemo(() => getEmojiByChar(), []);

  const sections = useMemo<SectionData[]>(() => {
    const trimmed = query.trim();
    if (trimmed) {
      const hits = searchEmojis(trimmed, entries, tone);
      return [
        {
          id: "search",
          label: "Search results",
          items: hits.map((e) => {
            const em = e.literal ? e.emoji : applySkinTone(e, tone);
            return { emoji: em, name: e.name, key: (e.literal ? "l:" : "s:") + em };
          }),
        },
      ];
    }
    const out: SectionData[] = [];
    if (recents.length > 0) {
      out.push({
        id: "recent",
        label: "Recently used",
        items: recents.map((em) => ({
          emoji: em,
          name: describeEmoji(em, byChar),
          key: "r:" + em,
        })),
      });
    }
    const grouped = new Map<EmojiCategoryId, SectionData["items"]>();
    for (const c of EMOJI_CATEGORIES) grouped.set(c.id, []);
    for (const e of entries) {
      const em = applySkinTone(e, tone);
      grouped.get(e.category)!.push({ emoji: em, name: e.name, key: e.category + ":" + e.emoji });
    }
    for (const c of EMOJI_CATEGORIES) {
      out.push({ id: c.id, label: c.label, items: grouped.get(c.id)! });
    }
    return out;
  }, [query, entries, byChar, recents, tone]);

  const tabs = useMemo<{ id: TabId; label: string }[]>(() => {
    const list: { id: TabId; label: string }[] = [];
    if (recents.length > 0) list.push({ id: "recent", label: "Recently used" });
    for (const c of EMOJI_CATEGORIES) list.push({ id: c.id, label: c.label });
    return list;
  }, [recents.length]);

  const visible = asSheet || pos !== null;

  useLayoutEffect(() => {
    if (visible) searchRef.current?.focus({ preventScroll: true });
  }, [visible]);

  useLayoutEffect(() => {
    if (asSheet) {
      setPos(null);
      return;
    }
    const el = ref.current;
    if (!el) return;
    const pr = el.getBoundingClientRect();
    const w = pr.width || 348;
    const h = pr.height || 408;
    const vw = window.innerWidth || 1000;
    const vh = window.innerHeight || 700;
    const ar = anchorRect ?? { left: vw / 2 - 16, right: vw / 2 + 16, top: vh / 2 - 16, bottom: vh / 2 + 16 };
    setPos(clampFullPickerRect(ar, { width: w, height: h }, { width: vw, height: vh }, 40));
  }, [anchorRect, asSheet]);

  useEffect(() => {
    const down = (e: MouseEvent) => {
      const target = e.target as Node | null;
      if (target && ref.current?.contains(target)) return;
      onClose();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        onClose();
      }
    };
    const onResize = () => {
      const nextNarrow = window.innerWidth <= 540;
      if (nextNarrow !== narrow) setNarrow(nextNarrow);
      if (!asSheet && !nextNarrow) onClose();
    };
    const onBlur = () => {
      if (!asSheet) onClose();
    };
    window.addEventListener("mousedown", down, true);
    window.addEventListener("keydown", key, true);
    window.addEventListener("resize", onResize);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("mousedown", down, true);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("blur", onBlur);
    };
  }, [asSheet, narrow, onClose]);

  const choose = (emoji: string) => {
    onPick(emoji);
    onClose();
  };

  const chooseTone = (id: number) => {
    const clean = saveSkinTone(id);
    setTone(clean);
  };

  const jumpToTab = (id: TabId) => {
    setActiveTab(id);
    const sec = sectionRefs.current[id];
    const body = bodyRef.current;
    if (sec && body) {
      if (typeof sec.scrollIntoView === "function") sec.scrollIntoView({ block: "start" });
      else body.scrollTop = sec.offsetTop;
    }
  };

  const onBodyScroll = () => {
    if (query.trim()) return;
    const body = bodyRef.current;
    if (!body) return;
    const top = body.scrollTop + 28;
    let current: TabId = tabs[0]?.id ?? "smileys";
    for (const t of tabs) {
      const sec = sectionRefs.current[t.id];
      if (sec && sec.offsetTop <= top) current = t.id;
    }
    if (current !== activeTab) setActiveTab(current);
  };

  const onSearchKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      const first = sections[0]?.items[0];
      if (query.trim() && first) {
        e.preventDefault();
        e.stopPropagation();
        choose(first.emoji);
      }
    } else if (e.key === "ArrowDown") {
      const firstBtn = bodyRef.current?.querySelector<HTMLButtonElement>("button.ep-cell");
      if (firstBtn) {
        e.preventDefault();
        e.stopPropagation();
        firstBtn.focus();
      }
    }
  };

  const onGridKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement | null;
    if (!target || !target.classList.contains("ep-cell")) return;
    const btns = Array.from(bodyRef.current?.querySelectorAll<HTMLButtonElement>("button.ep-cell") ?? []);
    const idx = btns.indexOf(target as HTMLButtonElement);
    if (idx < 0) return;

    const cols = asSheet ? 7 : 8;
    let next: number | null = null;
    if (e.key === "ArrowRight") next = Math.min(btns.length - 1, idx + 1);
    else if (e.key === "ArrowLeft") next = Math.max(0, idx - 1);
    else if (e.key === "ArrowDown") next = Math.min(btns.length - 1, idx + cols);
    else if (e.key === "ArrowUp") {
      if (idx < cols) {
        e.preventDefault();
        e.stopPropagation();
        searchRef.current?.focus();
        return;
      }
      next = Math.max(0, idx - cols);
    } else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = btns.length - 1;
    else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      searchRef.current?.focus();
      return;
    }

    if (next !== null) {
      e.preventDefault();
      e.stopPropagation();
      const el = btns[next];
      if (el) {
        el.focus();
        el.scrollIntoView?.({ block: "nearest" });
      }
    }
  };

  const isSearching = query.trim().length > 0;
  const shownPreview = preview ?? (isSearching && sections[0]?.items[0] ? sections[0].items[0] : null);

  const inner = (
    <>
      {asSheet ? <div className="grip" /> : null}
      <div className="ep-head">
        <div className="ep-search-wrap">
          <Icon name="search" className="ep-search-ic" />
          <input
            ref={searchRef}
            type="search"
            className="ep-search"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setPreview(null);
            }}
            onKeyDown={onSearchKeyDown}
            placeholder="Search emoji…"
            aria-label="Search emoji"
            autoComplete="off"
            spellCheck={false}
          />
          {query ? (
            <button
              type="button"
              className="ep-clear"
              aria-label="Clear search"
              title="Clear search"
              onClick={() => {
                setQuery("");
                searchRef.current?.focus();
              }}
            >
              <Icon name="close" />
            </button>
          ) : null}
        </div>
      </div>

      {!isSearching ? (
        <div className="ep-tabs" role="tablist" aria-label="Emoji categories">
          {tabs.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              className={"ep-tab" + (activeTab === t.id ? " on" : "")}
              aria-selected={activeTab === t.id}
              aria-label={t.label}
              title={t.label}
              onClick={() => jumpToTab(t.id)}
            >
              <Icon name={CAT_ICONS[t.id]} />
            </button>
          ))}
        </div>
      ) : null}

      <div ref={bodyRef} className="ep-body" onScroll={onBodyScroll} onKeyDown={onGridKeyDown}>
        {sections.every((s) => s.items.length === 0) ? (
          <div className="ep-empty">No emoji found</div>
        ) : (
          sections.map((sec) => (
            <section
              key={sec.id}
              className="ep-sec"
              data-emoji-cat={sec.id}
              ref={(el) => { sectionRefs.current[sec.id] = el; }}
            >
              <div className="ep-sec-h">{sec.label}</div>
              <div className="ep-grid" role="grid" aria-label={sec.label}>
                {sec.items.map((item, idx) => {
                  const active = mine.has(item.emoji);
                  const isTopHit = isSearching && idx === 0;
                  return (
                    <button
                      key={item.key}
                      type="button"
                      className={"ep-cell" + (active ? " mine" : "") + (isTopHit ? " top-hit" : "")}
                      aria-pressed={active}
                      aria-label={(active ? "Remove " : "React with ") + item.name}
                      title={item.name}
                      onMouseEnter={() => setPreview({ emoji: item.emoji, name: item.name })}
                      onFocus={() => setPreview({ emoji: item.emoji, name: item.name })}
                      onClick={(e) => {
                        e.stopPropagation();
                        choose(item.emoji);
                      }}
                    >
                      {item.emoji}
                    </button>
                  );
                })}
              </div>
            </section>
          ))
        )}
      </div>

      <div className="ep-foot">
        <div className="ep-prev">
          {shownPreview ? (
            <>
              <span className="ep-prev-em" aria-hidden="true">{shownPreview.emoji}</span>
              <span className="ep-prev-name">{shownPreview.name}</span>
            </>
          ) : (
            <span className="ep-prev-name dim">Choose an emoji</span>
          )}
        </div>
        <div className="ep-tones" role="radiogroup" aria-label="Skin tone">
          {SKIN_TONES.map((t) => (
            <button
              key={t.id}
              type="button"
              role="radio"
              data-tone={t.id}
              className={"ep-tone" + (tone === t.id ? " on" : "")}
              aria-checked={tone === t.id}
              aria-label={t.label}
              title={t.label}
              onClick={() => chooseTone(t.id)}
            >
              <span className="ep-tone-dot" style={{ background: t.swatch }} />
            </button>
          ))}
        </div>
      </div>
    </>
  );

  if (asSheet) {
    return createPortal(
      <>
        <div className="sheet-scrim react-sheet-scrim" onClick={onClose} />
        <div
          ref={ref}
          className="sheet emoji-sheet"
          role="dialog"
          aria-modal="true"
          aria-label="Choose an emoji"
          onClick={(e) => e.stopPropagation()}
        >
          {inner}
        </div>
      </>,
      document.body,
    );
  }

  return createPortal(
    <div
      ref={ref}
      className="pop emoji-picker"
      role="dialog"
      aria-label="Choose an emoji"
      style={{
        left: pos?.x ?? 8,
        top: pos?.y ?? 40,
        visibility: pos ? "visible" : "hidden",
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      onClick={(e) => e.stopPropagation()}
    >
      {inner}
    </div>,
    document.body,
  );
}
