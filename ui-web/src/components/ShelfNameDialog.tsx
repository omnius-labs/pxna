import { t } from "i18next";
import { useId, useRef, useState } from "react";

import { MAX_SHELF_NAME, type ShelfType } from "../library/shelves";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { Input } from "./ui/input";
import { RadioGroup, RadioGroupItem } from "./ui/radio-group";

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
    /// Asks for the Shelf type too, "通常" (Normal) or "タイムライン" (Timeline), which is normal until another is chosen.
    chooseType?: boolean;
    onClose(): void;
    /// Called with the trimmed name and the chosen type, which is normal when the dialog does not ask. The dialog stays open while it runs, and closes when it resolves.
    onSubmit(name: string, type: ShelfType): Promise<void>;
}

/// The dialog that asks for a Shelf's name, and for its type when creating one, for saving a search, creating a Shelf, and renaming one.
export function ShelfNameDialog({
    title,
    initial = "",
    submitLabel,
    chooseType,
    onClose,
    onSubmit,
}: ShelfNameDialogProps) {
    const input = useRef<HTMLInputElement>(null);
    const [name, setName] = useState(initial);
    const [type, setType] = useState<ShelfType>("normal");
    const [busy, setBusy] = useState(false);
    const error = shelfNameError(name);
    const errorId = useId();
    const unchanged = initial !== "" && name.trim() === initial;

    const submit = async () => {
        if (busy || error !== undefined || unchanged) return;
        setBusy(true);
        try {
            await onSubmit(name.trim(), type);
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
                        aria-describedby={name !== "" && error !== undefined ? errorId : undefined}
                        value={name}
                        readOnly={busy}
                        onChange={(event) => setName(event.target.value)}
                    />
                    {name !== "" && error !== undefined && (
                        <p id={errorId} className="text-sm text-destructive">
                            {error}
                        </p>
                    )}
                    {chooseType && (
                        <RadioGroup
                            aria-label={t("shelf.type")}
                            value={type}
                            disabled={busy}
                            onValueChange={(value) => setType(value === "timeline" ? "timeline" : "normal")}
                            className="grid gap-2"
                        >
                            {(["normal", "timeline"] as const).map((candidate) => (
                                <label
                                    key={candidate}
                                    htmlFor={`shelf-new-type-${candidate}`}
                                    className="flex cursor-pointer items-start gap-2"
                                >
                                    <RadioGroupItem
                                        id={`shelf-new-type-${candidate}`}
                                        value={candidate}
                                        className="mt-0.5"
                                    />
                                    <span>
                                        <span className="block">{t(`shelf.type_${candidate}`)}</span>
                                        <span className="block text-xs text-muted-foreground">
                                            {t(`shelf.type_${candidate}_hint`)}
                                        </span>
                                    </span>
                                </label>
                            ))}
                        </RadioGroup>
                    )}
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
