import { useQuery, useQueryClient } from "@tanstack/react-query";
import { t } from "i18next";
import { type ReactNode, useSyncExternalStore } from "react";
import { toast } from "sonner";

import { replaceShelf, savedShelfValue, shelfInput, shelvesQuery, withStart } from "../library/shelves";
import type { TreeNode } from "../library/tree";
import type { ShelfStart } from "../location";
import { NewShelfDialog } from "./NewShelfDialog";
import {
    ContextMenu,
    ContextMenuContent,
    ContextMenuItem,
    ContextMenuSeparator,
    ContextMenuSub,
    ContextMenuSubContent,
    ContextMenuSubTrigger,
    ContextMenuTrigger,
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

/// The dialog of "新しい Shelf…", which asks for a name and a Shelf type and creates a Shelf whose only start is the chosen folder. The frame of the screens renders it once.
export function NewShelfDialogHost() {
    const start = useSyncExternalStore(subscribe, () => pendingStart);
    if (start === undefined) return null;
    return (
        <NewShelfDialog
            key={`${start.libraryId}:${start.path}`}
            start={start}
            onClose={() => setPendingStart(undefined)}
        />
    );
}

/// The context menu of a node of the tree under a normal Shelf, which has "無視リストに追加" (Add to ignore list) for the folder or archive.
export function ShelfNodeMenu({
    node,
    narrow,
    ignore,
    children,
}: {
    node: TreeNode;
    narrow: boolean;
    ignore: (place: ShelfStart) => void;
    children: ReactNode;
}) {
    if (narrow) return children;
    return (
        <ContextMenu>
            <ContextMenuTrigger asChild>{children}</ContextMenuTrigger>
            <ContextMenuContent aria-label={t("shelf.nodeMenu")}>
                <ContextMenuItem onSelect={() => ignore({ libraryId: node.libraryId, path: node.path })}>
                    {t("shelf.addToIgnore")}
                </ContextMenuItem>
            </ContextMenuContent>
        </ContextMenu>
    );
}
