import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { Layers } from "lucide-react";
import type { MouseEvent } from "react";

import { shelvesQuery } from "../library/shelves";
import { shelfHref } from "../location";

interface ShelfListProps {
    /// The id of the open Shelf, which is highlighted.
    currentId?: string;
    /// Called after a Shelf is opened, so that the narrow screen's drawer closes.
    onOpen?: () => void;
}

/// The Shelves under the tree in the left area, in the order the daemon returns them.
export function ShelfList({ currentId, onOpen }: ShelfListProps) {
    const shelves = useQuery(shelvesQuery);
    const navigate = useNavigate();
    const open = (event: MouseEvent<HTMLAnchorElement>, href: string) => {
        if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        void navigate({ href });
        onOpen?.();
    };
    return (
        <section aria-label={t("shelf.list")} className="flex flex-col py-1">
            <h2 className="px-3 py-1 text-xs font-semibold text-muted-foreground">{t("shelf.heading")}</h2>
            {shelves.isError ? (
                <div className="flex items-center gap-2 px-3 py-1 text-muted-foreground">
                    <span>{t("shelf.loadFailed")}</span>
                    <button type="button" className="underline" onClick={() => void shelves.refetch()}>
                        {t("common.retry")}
                    </button>
                </div>
            ) : shelves.data === undefined ? (
                <p className="px-3 py-1 text-muted-foreground">{t("common.loading")}</p>
            ) : shelves.data.length === 0 ? (
                <p className="px-3 py-1 text-muted-foreground">{t("shelf.none")}</p>
            ) : (
                <ul className="flex flex-col">
                    {shelves.data.map((shelf) => {
                        const href = shelfHref(shelf.id);
                        const current = shelf.id === currentId;
                        return (
                            <li key={shelf.id}>
                                <a
                                    href={href}
                                    aria-current={current ? "page" : undefined}
                                    onClick={(event) => open(event, href)}
                                    className={`flex h-8 items-center gap-2 truncate px-3 outline-none hover:bg-sidebar-accent focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring ${current ? "bg-sidebar-accent text-sidebar-accent-foreground" : ""}`}
                                >
                                    <Layers className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                                    <span className="truncate">{shelf.name}</span>
                                </a>
                            </li>
                        );
                    })}
                </ul>
            )}
        </section>
    );
}
