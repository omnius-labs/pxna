import { t } from "i18next";
import { useRef, useState } from "react";

import { MAX_SHELF_NAME } from "../library/shelves";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { Input } from "./ui/input";

/// Why a Shelf's name is refused, or `undefined` when it is accepted: 1 to 100 characters after surrounding whitespace is trimmed.
export function shelfNameError(name: string): string | undefined {
    const trimmed = name.trim();
    if (trimmed === "") return t("shelf.nameRequired");
    if ([...trimmed].length > MAX_SHELF_NAME) return t("shelf.nameTooLong");
    return undefined;
}

interface ShelfNameDialogProps {
    title: string;
    /// The name the field starts with.
    initial?: string;
    submitLabel: string;
    onClose(): void;
    /// Called with the trimmed name. The dialog stays open while it runs, and closes when it resolves.
    onSubmit(name: string): Promise<void>;
}

/// The dialog that asks for a Shelf's name, for saving a search, creating a Shelf, and renaming one.
export function ShelfNameDialog({ title, initial = "", submitLabel, onClose, onSubmit }: ShelfNameDialogProps) {
    const input = useRef<HTMLInputElement>(null);
    const [name, setName] = useState(initial);
    const [busy, setBusy] = useState(false);
    const error = shelfNameError(name);
    const unchanged = initial !== "" && name.trim() === initial;

    const submit = async () => {
        if (busy || error !== undefined || unchanged) return;
        setBusy(true);
        try {
            await onSubmit(name.trim());
            onClose();
        } catch {
            input.current?.focus();
        } finally {
            setBusy(false);
        }
    };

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
                    event.preventDefault();
                    input.current?.focus();
                    input.current?.select();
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
                        <DialogDescription>{t("shelf.nameDescription")}</DialogDescription>
                    </DialogHeader>
                    <Input
                        ref={input}
                        aria-label={t("common.name")}
                        aria-invalid={name !== "" && error !== undefined}
                        value={name}
                        readOnly={busy}
                        onChange={(event) => setName(event.target.value)}
                    />
                    {name !== "" && error !== undefined && <p className="text-sm text-destructive">{error}</p>}
                    <DialogFooter>
                        <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
                            {t("common.cancel")}
                        </Button>
                        <Button type="submit" disabled={busy || error !== undefined || unchanged}>
                            {submitLabel}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
