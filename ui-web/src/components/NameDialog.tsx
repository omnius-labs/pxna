import { useQueryClient } from "@tanstack/react-query";
import { t } from "i18next";
import { useId, useRef, useState } from "react";
import { toast } from "sonner";
import { ApiError } from "../api/client";
import { useEntryActions } from "../library/actionContext";
import { childPath, createFolder, renameEntry, validateName } from "../library/entryActions";
import { toastError } from "../library/notify";
import { emptySelection } from "../library/selection";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { Input } from "./ui/input";

/// 名前を入れる操作の対象。`parent` と `path` は Library 相対パスで、ダイアログに示す。
export type NameTarget =
    | { type: "create"; libraryId: string; parent: string }
    | { type: "rename"; libraryId: string; path: string; folder: boolean };

interface NameDialogProps {
    target?: NameTarget;
    onClose(): void;
    /// 作成か名前の変更が成功したときに、閉じる前に呼ぶ。
    onDone(): void;
}

/// フォルダの作成と名前の変更の入力を受けるモーダルダイアログ。操作の対象の Library 相対パスを示す。
export function NameDialog({ target, onClose, onDone }: NameDialogProps) {
    if (!target) return null;
    const key = target.type === "create" ? `create:${target.libraryId}:${target.parent}` : `rename:${target.path}`;
    return <NameForm key={key} target={target} onClose={onClose} onDone={onDone} />;
}

function basename(path: string): string {
    return path.slice(path.lastIndexOf("/") + 1);
}

function NameForm({ target, onClose, onDone }: NameDialogProps & { target: NameTarget }) {
    const client = useQueryClient();
    const input = useRef<HTMLInputElement>(null);
    const initialName = target.type === "rename" ? basename(target.path) : "";
    const folder = target.type === "create" || target.folder;
    const [name, setName] = useState(initialName);
    const [busy, setBusy] = useState(false);
    // The daemon's rejection of the name last sent. Changing the name clears it.
    const [rejection, setRejection] = useState<string>();
    const errorId = useId();
    const reason = validateName(name);
    const invalid = reason !== undefined || (target.type === "rename" && name === initialName);
    // An empty name needs no text: why the button cannot be pressed is in plain sight.
    const message = reason === "slash" ? t("nameDialog.slash") : reason === "dot" ? t("nameDialog.dot") : rejection;

    const submit = async () => {
        if (busy || invalid) return;
        setBusy(true);
        try {
            if (target.type === "create") {
                await createFolder(client, target.libraryId, childPath(target.parent, name));
                toast.success(t("nameDialog.created"));
            } else {
                await renameEntry(client, target.libraryId, { path: target.path, folder: target.folder }, name);
                toast.success(t("nameDialog.renamed"));
            }
            onDone();
            onClose();
        } catch (error) {
            // A rejection of the name goes below the field; one of the place or of the request goes to a toast.
            if (error instanceof ApiError && error.status === 409) setRejection(t("nameDialog.exists"));
            else if (error instanceof ApiError && error.status === 400) setRejection(t("nameDialog.invalid"));
            else
                toastError(
                    error instanceof ApiError && error.status === 403 ? t("nameDialog.locked") : t("nameDialog.failed"),
                );
            input.current?.focus();
        } finally {
            setBusy(false);
        }
    };

    const title = target.type === "create" ? t("nameDialog.createTitle") : t("nameDialog.renameTitle");
    const place = target.type === "create" ? target.parent : target.path;
    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open && !busy) onClose();
            }}
        >
            <DialogContent
                showCloseButton={false}
                onOpenAutoFocus={(event) => {
                    // 名前の変更では、拡張子を除いた部分を選ぶ。
                    event.preventDefault();
                    input.current?.focus();
                    const dot = initialName.lastIndexOf(".");
                    input.current?.setSelectionRange(0, !folder && dot > 0 ? dot : initialName.length);
                }}
            >
                <form
                    className="grid gap-4"
                    onSubmit={(event) => {
                        event.preventDefault();
                        void submit();
                    }}
                >
                    <DialogHeader>
                        <DialogTitle>{title}</DialogTitle>
                        <DialogDescription>
                            {target.type === "create" ? t("nameDialog.createIn") : t("nameDialog.target")}:{" "}
                            <span className="break-all">{place}</span>
                        </DialogDescription>
                    </DialogHeader>
                    <Input
                        ref={input}
                        aria-label={t("common.name")}
                        aria-invalid={message !== undefined}
                        aria-describedby={message !== undefined ? errorId : undefined}
                        value={name}
                        readOnly={busy}
                        onChange={(event) => {
                            setName(event.target.value);
                            setRejection(undefined);
                        }}
                    />
                    {message !== undefined && (
                        <p id={errorId} className="text-sm text-destructive">
                            {message}
                        </p>
                    )}
                    <DialogFooter>
                        <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
                            {t("common.cancel")}
                        </Button>
                        <Button type="submit" disabled={busy || invalid}>
                            {target.type === "create" ? t("nameDialog.create") : t("nameDialog.change")}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/// `EntryActionContext` の `editing` に従って、名前のダイアログを開く。フォルダ表示とタイムラインの画面が、文脈の中に置く。
export function EntryNameDialog() {
    const actions = useEntryActions();
    const editing = actions?.editing;
    if (!actions || actions.narrow || !editing) return null;
    const target: NameTarget =
        editing.type === "create"
            ? { type: "create", libraryId: editing.libraryId ?? actions.libraryId, parent: editing.parent }
            : { type: "rename", libraryId: actions.libraryId, path: editing.path, folder: editing.folder };
    return <NameDialog target={target} onClose={actions.finish} onDone={() => actions.setSelection(emptySelection)} />;
}
