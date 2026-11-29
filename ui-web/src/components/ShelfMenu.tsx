import { useQuery, useQueryClient } from "@tanstack/react-query";
import { t } from "i18next";
import { useSyncExternalStore } from "react";
import { toast } from "sonner";

import {
    createShelf,
    replaceShelf,
    savedShelfValue,
    shelfInput,
    shelvesQuery,
    startShelfValue,
    withStart,
} from "../library/shelves";
import type { ShelfStart } from "../location";
import { ShelfNameDialog } from "./ShelfNameDialog";
import {
    ContextMenuItem,
    ContextMenuSeparator,
    ContextMenuSub,
    ContextMenuSubContent,
    ContextMenuSubTrigger,
} from "./ui/context-menu";

/// The folder whose "新しい Shelf…" was chosen. The menu closes when an item is chosen, so the dialog lives outside it, in `NewShelfDialogHost`.
let pendingStart: ShelfStart | undefined;
const listeners = new Set<() => void>();
function setPendingStart(start: ShelfStart | undefined) {
    pendingStart = start;
    for (const listener of listeners) listener();
}
function subscribe(listener: () => void) {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

/// "Shelf に追加…" for a folder or an archive: the Shelves, each adding it as a start, and "新しい Shelf…" last.
export function AddToShelfSubmenu({ start }: { start: ShelfStart }) {
    const client = useQueryClient();
    const shelves = useQuery(shelvesQuery);
    const add = async (id: string) => {
        const shelf = shelves.data?.shelves.find((candidate) => candidate.id === id);
        if (shelf === undefined) return;
        const value = withStart(savedShelfValue(shelf), start);
        if (value === undefined) {
            toast.info(t("shelf.alreadyAdded", { name: shelf.name }));
            return;
        }
        try {
            await replaceShelf(client, id, shelfInput(shelf.name, value));
            toast.success(t("shelf.added", { name: shelf.name }));
        } catch {
            toast.error(t("shelf.addFailed"));
        }
    };
    return (
        <ContextMenuSub>
            <ContextMenuSubTrigger>{t("shelf.addTo")}</ContextMenuSubTrigger>
            <ContextMenuSubContent>
                {(shelves.data?.shelves ?? []).map((shelf) => (
                    <ContextMenuItem key={shelf.id} onSelect={() => void add(shelf.id)}>
                        {shelf.name}
                    </ContextMenuItem>
                ))}
                {(shelves.data?.shelves ?? []).length > 0 && <ContextMenuSeparator />}
                <ContextMenuItem onSelect={() => setPendingStart(start)}>{t("shelf.newShelf")}</ContextMenuItem>
            </ContextMenuSubContent>
        </ContextMenuSub>
    );
}

/// The name dialog of "新しい Shelf…", which creates a Shelf whose only start is the chosen folder. The frame of the screens renders it once.
export function NewShelfDialogHost() {
    const client = useQueryClient();
    const start = useSyncExternalStore(subscribe, () => pendingStart);
    if (start === undefined) return null;
    return (
        <ShelfNameDialog
            key={`${start.libraryId}:${start.path}`}
            title={t("shelf.nameTitle")}
            submitLabel={t("shelf.saveAs")}
            onClose={() => setPendingStart(undefined)}
            onSubmit={async (name) => {
                try {
                    await createShelf(client, shelfInput(name, startShelfValue(start)));
                    toast.success(t("shelf.created", { name }));
                } catch (error) {
                    toast.error(t("shelf.createFailed"));
                    throw error;
                }
            }}
        />
    );
}
