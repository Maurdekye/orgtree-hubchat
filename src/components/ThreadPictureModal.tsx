import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type PictureCrop, type Thread } from "../api";
import { Icon } from "../lib/icons";
import { errText } from "../lib/native";
import { seedThreadPicture } from "../lib/pictures";
import { refreshThreads, useSnap } from "../lib/store";
import { threadPictureWhyNot } from "../lib/threads";
import { closeThreadPictureModal, useThreadPictureModal } from "../lib/threadui";
import { toast } from "../lib/toast";
import { SquareCrop } from "./SquareCrop";
import { Modal, ModalHead, ThreadMark, usePlatform } from "./ui";

const MAX_INPUT_BYTES = 5 * 1024 * 1024;

/** The picture editor of a thread and of a feed (one editor, UX symmetry): the current mark, a file chosen and its square
 *  crop, Save and Remove. `store` keeps the picture (data and crop) or clears it (null) and answers the toast's words;
 *  `resetKey` starts it afresh for another target; `off` says why it can't change now. */
export function PictureModal({ resetKey, kind, name, mark, hasPic, help, off, store, onClose }: {
  resetKey: string; kind: "thread" | "feed"; name: string; mark: ReactNode; hasPic: boolean; help: string; off: string | null;
  store: (data: string | null, crop?: PictureCrop) => Promise<string>; onClose: () => void;
}) {
  const platform = usePlatform();
  const [selected, setSelected] = useState<{ data: string; preview: string; width: number; height: number } | null>(null);
  const [crop, setCrop] = useState<PictureCrop>({ x: 0.5, y: 0.5, size: 1 });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const fileInput = useRef<HTMLInputElement>(null);
  const intent = useRef(0);

  useEffect(() => {
    intent.current++;
    setSelected(null);
    setCrop({ x: 0.5, y: 0.5, size: 1 });
    setError("");
    setBusy(false);
    return () => { intent.current++; };
  }, [resetKey]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [busy, onClose]);

  const choose = async (file: File | undefined) => {
    const request = ++intent.current;
    setError("");
    setSelected(null);
    if (!file) return;
    if (file.size > MAX_INPUT_BYTES) {
      setError("Choose an image up to 5 MiB.");
      return;
    }
    setBusy(true);
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      let binary = "";
      for (let at = 0; at < bytes.length; at += 8192) {
        binary += String.fromCharCode(...bytes.subarray(at, at + 8192));
      }
      const data = btoa(binary);
      const preview = await api.picturePreview(data);
      if (request !== intent.current) return;
      setSelected({ data, preview: "data:image/png;base64," + preview.data, width: preview.width, height: preview.height });
      setCrop({ x: 0.5, y: 0.5, size: 1 });
    } catch (e) {
      if (request === intent.current) setError(errText(e));
    } finally {
      if (request === intent.current) setBusy(false);
    }
  };

  const save = async (remove: boolean) => {
    if (busy || off) return;
    const request = ++intent.current;
    setBusy(true);
    setError("");
    try {
      const said = await store(remove ? null : selected!.data, remove ? undefined : crop);
      if (request === intent.current) {
        toast(said);
        onClose();
      }
    } catch (e) {
      if (request === intent.current) setError(errText(e));
    } finally {
      if (request === intent.current) setBusy(false);
    }
  };

  const title = kind === "thread" ? "Thread picture" : "Feed picture";
  const side = selected ? Math.min(selected.width, selected.height) * crop.size : 1;
  const body = (
    <div className="tpic-body">
      <div className="tpic-head-row">
        <span className={"tpic-current" + (hasPic ? " has-pic" : "")}>{mark}</span>
        <div className="tpic-meta">
          <div className="tpic-name">{name}</div>
          <div className="help">{help}</div>
        </div>
      </div>
      <input
        ref={fileInput}
        type="file"
        hidden
        aria-label={"Choose " + kind + " picture"}
        accept="image/png,image/jpeg,image/webp"
        disabled={busy || !!off}
        onChange={(e) => { void choose(e.currentTarget.files?.[0]); e.currentTarget.value = ""; }}
      />
      {off ? <p className="help bad" role="alert">{off}</p> : null}
      {selected ? (
        <div className="tpic-crop-wrap">
          <SquareCrop key={selected.preview} src={selected.preview} width={selected.width} height={selected.height} value={crop} onChange={setCrop} disabled={busy} />
          <div className="tpic-preview-box" aria-label="Square crop preview">
            <img
              alt={"Selected " + kind + " picture crop"}
              src={selected.preview}
              style={{
                position: "absolute",
                maxWidth: "none",
                width: (selected.width / side) * 144,
                height: (selected.height / side) * 144,
                left: -((selected.width - side) * crop.x) / side * 144,
                top: -((selected.height - side) * crop.y) / side * 144,
              }}
            />
          </div>
        </div>
      ) : null}
      {busy ? <p className="help" role="status">Processing picture…</p> : null}
      {error ? <p className="help bad" role="alert">{error}</p> : null}
      <div className="tpic-acts">
        <button type="button" className="btn" disabled={busy || !!off} onClick={() => fileInput.current?.click()}>
          <Icon name="image" />{selected ? "Choose another" : hasPic ? "Choose new image" : "Choose image"}
        </button>
        {hasPic ? (
          <button type="button" className="btn ghost danger" disabled={busy || !!off} onClick={() => void save(true)}>
            <Icon name="delete" />Remove
          </button>
        ) : null}
        <span className="tpic-spacer" />
        <button type="button" className="btn ghost" disabled={busy} onClick={onClose}>Cancel</button>
        {selected ? (
          <button type="button" className="btn primary" disabled={busy || !!off} onClick={() => void save(false)}>
            Save picture
          </button>
        ) : null}
      </div>
    </div>
  );

  if (platform === "android") {
    return (
      <>
        <div className="sheet-scrim" onClick={() => { if (!busy) onClose(); }} />
        <div className="dialog tpic-dialog" role="dialog" aria-modal="true" aria-labelledby="tpic-title">
          <h4 id="tpic-title">{hasPic ? title : "Set " + kind + " picture"}</h4>
          {body}
        </div>
      </>
    );
  }
  return (
    <Modal onClose={() => { if (!busy) onClose(); }} className="tpic-modal">
      <ModalHead title={hasPic ? title : "Set " + kind + " picture"} onClose={busy ? undefined : onClose} />
      <div className="modal-b">{body}</div>
    </Modal>
  );
}

export function ThreadPictureModal({ thread, onClose }: { thread: Thread; onClose: () => void }) {
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? null;
  const hubs = snap.state?.hubs || [];
  return (
    <PictureModal resetKey={JSON.stringify([thread.key, thread.of])} kind="thread" name={thread.thread} mark={<ThreadMark t={thread} size="modal" />}
      hasPic={!!thread.picture?.sha256} help="Static PNG, JPEG or WebP · up to 5 MiB and 16 megapixels. Visible to both sides of this thread."
      off={threadPictureWhyNot(thread, hubs)} onClose={onClose}
      store={async (data, crop) => {
        const rec = await api.setThreadPicture(thread.contact, thread.thread, thread.of, data, crop);
        seedThreadPicture(owner, thread.contact, thread.thread, thread.of, rec);
        await refreshThreads();
        return data === null ? "Thread picture removed" : "Thread picture saved";
      }} />
  );
}

export function ThreadPictureModalHost() {
  const target = useThreadPictureModal();
  const snap = useSnap();
  const thread = target ? snap.threads.find((t) => t.contact === target.contact && t.thread === target.thread) : undefined;
  useEffect(() => {
    if (target && !thread) closeThreadPictureModal();
  }, [target, thread]);
  if (!thread) return null;
  return <ThreadPictureModal thread={thread} onClose={() => { closeThreadPictureModal(); }} />;
}
