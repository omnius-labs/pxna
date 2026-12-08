import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { ChevronDown, ChevronRight, Layers, Plus } from "lucide-react";
import { type DragEvent, type MouseEvent, useState } from "react";
import { readExpandedShelves, writeExpandedShelves } from "../library/expandedShelves";
import { toastError } from "../library/notify";
import { useNarrowScreen } from "../library/preferences";
import {
    deleteShelf,
    reorderShelves,
    replaceShelf,
    type Shelf,
    savedShelfValue,
    shelfInput,
    shelfListing,
    shelvesQuery,
} from "../library/shelves";
import { shelfHref } from "../location";
import { NewShelfDialog } from "./NewShelfDialog";
import { ShelfMonths, type ShelfMonthsProps } from "./ShelfMonths";
import { ShelfNameDialog } from "./ShelfNameDialog";
import { type ShelfNodesProps, ShelfTree } from "./ShelfTree";
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from "./ui/alert-dialog";
import { Button } from "./ui/button";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger } from "./ui/context-menu";

interface ShelfListProps {
    /// The id of the open Shelf, which is highlighted.
    currentId?: string;
    /// Called after a Shelf is pressed, so that the narrow screen's drawer closes. The create button does not call it, because the drawer holds the conditions to enter.
    onOpen?: () => void;
    /// The years and months of the open Shelf in the timeline Layout, under its row.
    months?: ShelfMonthsProps;
    /// The folders and archives of the open normal Shelf, as a tree under its row.
    nodes?: ShelfNodesProps;
}

/// The order with `moved` placed before `target`, or after it when moving down.
export function movedOrder(ids: readonly string[], moved: string, target: string): string[] {
    const from = ids.indexOf(moved);
    const to = ids.indexOf(target);
    if (from < 0 || to < 0 || from === to) return [...ids];
    const next = ids.filter((id) => id !== moved);
    next.splice(to, 0, moved);
    return next;
}

/// The list of Shelves in the Shelf tab, in the order the daemon returns them, with the button that creates one.
/// On a wide screen, each Shelf has a context menu to rename, move up or down, and delete it, and can be dragged to reorder.
export function ShelfList({ currentId, onOpen, months, nodes }: ShelfListProps) {
    const shelves = useQuery(shelvesQuery);
    const client = useQueryClient();
    const navigate = useNavigate();
    const narrow = useNarrowScreen();
    const [renaming, setRenaming] = useState<Shelf>();
    const [deleting, setDeleting] = useState<Shelf>();
    const [dragged, setDragged] = useState<string>();
    const [creating, setCreating] = useState(false);
    const [expanded, setExpanded] = useState(() => {
        const ids = readExpandedShelves();
        if (currentId !== undefined) ids.add(currentId);
        return ids;
    });
    const [seenCurrent, setSeenCurrent] = useState(currentId);
    // Opening a Shelf expands it, but collapsing it afterwards stays collapsed until another Shelf is opened.
    if (currentId !== seenCurrent) {
        setSeenCurrent(currentId);
        if (currentId !== undefined && !expanded.has(currentId)) {
            const next = new Set(expanded);
            next.add(currentId);
            setExpanded(next);
            writeExpandedShelves(next);
        }
    }
    const toggleExpanded = (id: string) => {
        setExpanded((previous) => {
            const next = new Set(previous);
            if (!next.delete(id)) next.add(id);
            writeExpandedShelves(next);
            return next;
        });
    };

    const follow = (event: MouseEvent<HTMLElement>, href: string, close = true) => {
        if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        void navigate({ href });
        if (close) onOpen?.();
    };
    const ids = (shelves.data?.shelves ?? []).map((shelf) => shelf.id);
    /// Moves a Shelf to the place of another, by dragging or from the context menu.
    const reorder = async (moved: string, target: string) => {
        if (moved === target) return;
        try {
            await reorderShelves(client, movedOrder(ids, moved, target));
        } catch {
            toastError(t("shelf.reorderFailed"));
        }
    };
    const drop = async (event: DragEvent<HTMLLIElement>, target: string) => {
        event.preventDefault();
        const moved = dragged;
        setDragged(undefined);
        if (moved !== undefined) await reorder(moved, target);
    };

    return (
        <section aria-label={t("shelf.list")} className="flex flex-col py-1">
            <div className="flex items-center justify-between pr-1">
                <h2 className="px-3 py-1 text-xs font-semibold text-muted-foreground">{t("shelf.list")}</h2>
                <Button
                    variant="ghost"
                    size="icon"
                    className="size-6"
                    aria-label={t("shelf.create")}
                    title={t("shelf.create")}
                    onClick={() => setCreating(true)}
                >
                    <Plus />
                </Button>
            </div>
            {shelves.isError ? (
                <div className="flex items-center gap-2 px-3 py-1 text-muted-foreground">
                    <span>{t("shelf.loadFailed")}</span>
                    <button type="button" className="underline" onClick={() => void shelves.refetch()}>
                        {t("common.retry")}
                    </button>
                </div>
            ) : shelves.data === undefined ? (
                <p className="px-3 py-1 text-muted-foreground">{t("common.loading")}</p>
            ) : shelves.data.shelves.length === 0 ? (
                <p className="px-3 py-1 text-muted-foreground">{t("shelf.none")}</p>
            ) : (
                <ul className="flex flex-col">
                    {shelves.data.shelves.map((shelf, index) => {
                        const previous = ids[index - 1];
                        const next = ids[index + 1];
                        const href = shelfHref(shelf.id);
                        const current = shelf.id === currentId;
                        const open = expanded.has(shelf.id);
                        const link = (
                            <a
                                href={href}
                                aria-current={current ? "page" : undefined}
                                draggable={!narrow}
                                onDragStart={(event) => {
                                    event.dataTransfer.effectAllowed = "move";
                                    // Firefox starts a drag only when it carries data.
                                    event.dataTransfer.setData("text/plain", shelf.name);
                                    setDragged(shelf.id);
                                }}
                                onDragEnd={() => setDragged(undefined)}
                                onClick={(event) => follow(event, href)}
                                className={`flex h-8 min-w-0 flex-1 items-center gap-2 truncate px-2 outline-none max-md:h-11 hover:bg-sidebar-accent focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring ${current ? "bg-sidebar-accent text-sidebar-accent-foreground" : ""} ${dragged === shelf.id ? "opacity-50" : ""}`}
                            >
                                <Layers className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                                <span className="truncate" title={shelf.name}>
                                    {shelf.name}
                                </span>
                            </a>
                        );
                        return (
                            <li
                                key={shelf.id}
                                data-shelf={shelf.id}
                                onDragOver={(event) => {
                                    if (dragged !== undefined) event.preventDefault();
                                }}
                                onDrop={(event) => void drop(event, shelf.id)}
                            >
                                <div className="flex items-center">
                                    <button
                                        type="button"
                                        aria-expanded={open}
                                        aria-label={
                                            open
                                                ? t("shelf.collapse", { name: shelf.name })
                                                : t("shelf.expand", { name: shelf.name })
                                        }
                                        className="flex size-6 shrink-0 items-center justify-center outline-none hover:bg-sidebar-accent max-md:h-11 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
                                        onClick={() => toggleExpanded(shelf.id)}
                                    >
                                        {open ? (
                                            <ChevronDown className="size-3.5" />
                                        ) : (
                                            <ChevronRight className="size-3.5" />
                                        )}
                                    </button>
                                    {narrow ? (
                                        link
                                    ) : (
                                        <ContextMenu>
                                            <ContextMenuTrigger asChild>{link}</ContextMenuTrigger>
                                            <ContextMenuContent aria-label={t("shelf.menu")}>
                                                <ContextMenuItem
                                                    onSelect={() => requestAnimationFrame(() => setRenaming(shelf))}
                                                >
                                                    {t("shelf.rename")}
                                                </ContextMenuItem>
                                                {previous !== undefined && (
                                                    <ContextMenuItem onSelect={() => void reorder(shelf.id, previous)}>
                                                        {t("shelf.moveUp")}
                                                    </ContextMenuItem>
                                                )}
                                                {next !== undefined && (
                                                    <ContextMenuItem onSelect={() => void reorder(shelf.id, next)}>
                                                        {t("shelf.moveDown")}
                                                    </ContextMenuItem>
                                                )}
                                                <ContextMenuItem onSelect={() => setDeleting(shelf)}>
                                                    {t("shelf.delete")}
                                                </ContextMenuItem>
                                            </ContextMenuContent>
                                        </ContextMenu>
                                    )}
                                </div>
                                {open && current && months !== undefined && <ShelfMonths {...months} />}
                                {open && current && nodes !== undefined && <ShelfTree {...nodes} />}
                                {open &&
                                    !current &&
                                    shelf.type === "timeline" &&
                                    (() => {
                                        const listing = shelfListing(savedShelfValue(shelf), undefined, undefined);
                                        return (
                                            <ShelfMonths
                                                source={{ scope: listing.scope, filter: listing.filter }}
                                                activeMonth={undefined}
                                                onSelectMonth={(month) => {
                                                    void navigate({ href: shelfHref(shelf.id, undefined, month) });
                                                    onOpen?.();
                                                }}
                                                monthHref={(month) => shelfHref(shelf.id, undefined, month)}
                                            />
                                        );
                                    })()}
                                {open && !current && shelf.type === "normal" && (
                                    <ShelfTree
                                        locations={shelf.scope.locations}
                                        excludePatterns={shelf.scope.excludePatterns ?? []}
                                        node={undefined}
                                        interactive={false}
                                        onSelect={(selected) => {
                                            void navigate({
                                                href: shelfHref(shelf.id, undefined, undefined, selected),
                                            });
                                            onOpen?.();
                                        }}
                                    />
                                )}
                            </li>
                        );
                    })}
                </ul>
            )}
            {creating && <NewShelfDialog onClose={() => setCreating(false)} />}
            {renaming !== undefined && (
                <ShelfNameDialog
                    title={t("shelf.renameTitle")}
                    initial={renaming.name}
                    submitLabel={t("shelf.rename")}
                    onClose={() => setRenaming(undefined)}
                    onSubmit={async (name) => {
                        try {
                            await replaceShelf(client, renaming.id, shelfInput(name, savedShelfValue(renaming)));
                        } catch (error) {
                            toastError(t("shelf.renameFailed"));
                            throw error;
                        }
                    }}
                />
            )}
            <AlertDialog open={deleting !== undefined} onOpenChange={(open) => !open && setDeleting(undefined)}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{t("shelf.deleteTitle", { name: deleting?.name ?? "" })}</AlertDialogTitle>
                        <AlertDialogDescription>{t("shelf.deleteDescription")}</AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel>
                        <AlertDialogAction
                            onClick={() => {
                                const target = deleting;
                                if (target === undefined) return;
                                deleteShelf(client, target.id).catch(() => toastError(t("shelf.deleteFailed")));
                            }}
                        >
                            {t("shelf.delete")}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </section>
    );
}
