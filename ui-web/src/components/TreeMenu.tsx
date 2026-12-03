import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { folderListingStore } from "../library/listing";
import { folderQuery } from "../library/queries";
import { useTransfer } from "../library/transfer";
import type { TreeNode } from "../library/tree";
import { folderPlace, requestSearchBar } from "../library/useSearchBar";
import { browseHref, parentPath, type ShelfStart } from "../location";
import { AddToShelfSubmenu } from "./ShelfMenu";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger } from "./ui/context-menu";

export function TreeMenu({
    node,
    narrow,
    children,
    onCreate,
    onRename,
    onDelete,
    shelfNode,
}: {
    node: TreeNode;
    narrow: boolean;
    children: ReactNode;
    onCreate(): void;
    onRename(): void;
    onDelete(): void;
    /// Given for a node of the tree under a normal Shelf, whose menu adds "Show in folder" and "無視リストに追加" to the folder menu.
    shelfNode?: { ignore?: (place: ShelfStart) => void };
}) {
    const transfer = useTransfer();
    const navigate = useNavigate();
    const [open, setOpen] = useState(false);
    const preserveFocus = useRef(false);
    const client = useQueryClient();
    const [detailOwner] = useState(() => ({}));
    useEffect(() => {
        if (!open || narrow || node.path === "/") return;
        const parent = node.path.slice(0, node.path.lastIndexOf("/")) || "/";
        const store = folderListingStore(client, node.libraryId, parent, { key: "name", order: "asc" }, true);
        store.setDetailPriority(detailOwner, [node.path]);
        return () => store.releaseDetailPriority(detailOwner);
    }, [open, narrow, node.libraryId, node.path, client, detailOwner]);
    const folder = useQuery({ ...folderQuery(node.libraryId, node.path), enabled: !narrow && open });
    if (narrow) return children;
    const canCreate = node.kind === "folder" && !node.readonly && folder.isSuccess && !folder.data.metadata.readonly;
    return (
        <ContextMenu onOpenChange={setOpen}>
            <ContextMenuTrigger asChild>{children}</ContextMenuTrigger>
            <ContextMenuContent
                onCloseAutoFocus={(event) => {
                    if (preserveFocus.current) {
                        event.preventDefault();
                        preserveFocus.current = false;
                    }
                }}
            >
                <ContextMenuItem
                    disabled={!canCreate}
                    onSelect={() => {
                        preserveFocus.current = true;
                        requestAnimationFrame(onCreate);
                    }}
                >
                    {t("common.newFolder")}
                </ContextMenuItem>
                <ContextMenuItem
                    disabled={!transfer?.canPaste || !canCreate}
                    onSelect={() => {
                        void transfer?.paste({ libraryId: node.libraryId, path: node.path });
                    }}
                >
                    {t("common.paste")}
                </ContextMenuItem>
                <ContextMenuItem
                    onSelect={() => {
                        requestSearchBar(folderPlace(node.libraryId, node.path));
                        void navigate({ href: browseHref({ libraryId: node.libraryId, path: node.path }) });
                    }}
                >
                    {t("common.searchInFolder")}
                </ContextMenuItem>
                {shelfNode !== undefined && (
                    <>
                        <ContextMenuItem
                            onSelect={() =>
                                void navigate({
                                    href: browseHref({
                                        libraryId: node.libraryId,
                                        path: node.path === "/" ? "/" : parentPath(node.path),
                                        ...(node.path === "/" ? {} : { reveal: node.path.split("/").at(-1) }),
                                    }),
                                })
                            }
                        >
                            {t("common.showInFolder")}
                        </ContextMenuItem>
                        {shelfNode.ignore !== undefined && (
                            <ContextMenuItem
                                onSelect={() => shelfNode.ignore?.({ libraryId: node.libraryId, path: node.path })}
                            >
                                {t("shelf.addToIgnore")}
                            </ContextMenuItem>
                        )}
                    </>
                )}
                <AddToShelfSubmenu start={{ libraryId: node.libraryId, path: node.path }} />
                {node.path !== "/" && (
                    <>
                        <ContextMenuItem
                            disabled={node.readonly}
                            onSelect={() => {
                                preserveFocus.current = true;
                                requestAnimationFrame(onRename);
                            }}
                        >
                            {t("common.rename")}
                        </ContextMenuItem>
                        <ContextMenuItem disabled={node.readonly} onSelect={onDelete}>
                            {t("common.delete")}
                        </ContextMenuItem>
                    </>
                )}
            </ContextMenuContent>
        </ContextMenu>
    );
}
