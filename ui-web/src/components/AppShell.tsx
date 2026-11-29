import { t } from "i18next";
import { type ReactNode, useState } from "react";

import {
    INFO_PANEL_WIDTH,
    INFO_PANEL_WIDTH_KEY,
    TIMELINE_WIDTH,
    TIMELINE_WIDTH_KEY,
    TREE_WIDTH,
    TREE_WIDTH_KEY,
    usePanelWidth,
} from "../library/panelWidth";
import { useNarrowScreen } from "../library/preferences";
import type { BrowseLocation } from "../location";
import { ActivityPanel } from "./ActivityPanel";
import { ResizeHandle } from "./ResizeHandle";
import { ShelfList } from "./ShelfList";
import { NewShelfDialogHost } from "./ShelfMenu";
import { NarrowHeader, type ShelfChrome, Toolbar } from "./Toolbar";
import { Tree } from "./Tree";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";

interface AppShellProps {
    /// 今いる位置。ツリーで強調し、パンくずに出す。
    location?: BrowseLocation;
    /// The open Shelf. It is highlighted in the left area, its name replaces the breadcrumb, and on a narrow screen its field row is below the header.
    shelf?: ShelfChrome;
    /// タイムラインか。パンくずの代わりに「タイムライン」と出す。
    timeline?: boolean;
    /// The left area of the timeline screen, in place of the tree and the Shelves. On a narrow screen it is in the drawer, and the argument closes the drawer.
    sidebar?: (close: () => void) => ReactNode;
    /// ツールバーの右に並べる操作。
    actions?: ReactNode;
    children?: ReactNode;
    /// 内容の右に置くパネル。広い画面にだけ出す。
    panel?: ReactNode;
    /// 下のステータスバー。狭い画面には出さない。
    footer?: ReactNode;
}

/// ツールバー、左のツリー、右の内容、下のステータスバーを持つ画面の外枠。
/// 狭い画面では、ツリーをドロワーに畳み、ステータスバーを出さない。
export function AppShell({
    location,
    shelf,
    timeline = false,
    sidebar,
    actions,
    children,
    panel,
    footer,
}: AppShellProps) {
    const narrow = useNarrowScreen();
    const [drawerOpen, setDrawerOpen] = useState(false);

    // フォルダを選んで位置が変わったら、ドロワーを閉じる。位置を移すたびに effect で状態を直すと再描画が重なるので、描画の中で前の位置と比べて直す。
    const key =
        location !== undefined
            ? `${location.libraryId}:${location.path}`
            : shelf !== undefined
              ? `shelf:${shelf.id ?? ""}`
              : undefined;
    const [seenKey, setSeenKey] = useState(key);
    if (key !== seenKey) {
        setSeenKey(key);
        setDrawerOpen(false);
    }

    const treeWidth = usePanelWidth(TREE_WIDTH_KEY, TREE_WIDTH);
    const timelineWidth = usePanelWidth(TIMELINE_WIDTH_KEY, TIMELINE_WIDTH);
    const panelWidth = usePanelWidth(INFO_PANEL_WIDTH_KEY, INFO_PANEL_WIDTH);
    const leftWidth = timeline ? timelineWidth : treeWidth;
    const closeDrawer = () => setDrawerOpen(false);
    const left = sidebar ? (
        <div className="h-full overflow-y-auto">{sidebar(closeDrawer)}</div>
    ) : (
        <div className="flex h-full flex-col">
            <section aria-label={t("appShell.libraryNav")} className="flex min-h-0 flex-1 flex-col pt-1">
                <h2 className="px-3 py-1 text-xs font-semibold text-muted-foreground">{t("appShell.libraryNav")}</h2>
                <div className="min-h-0 flex-1">
                    <Tree location={location} />
                </div>
            </section>
            <div className="max-h-[40%] shrink-0 overflow-y-auto border-t">
                <ShelfList currentId={shelf?.id} onOpen={closeDrawer} />
            </div>
        </div>
    );

    if (narrow) {
        return (
            <div className="flex h-dvh flex-col bg-background text-sm text-foreground">
                <NarrowHeader
                    location={location}
                    shelf={shelf}
                    timeline={timeline}
                    actions={actions}
                    onOpenTree={() => setDrawerOpen(true)}
                />
                <main className="min-h-0 flex-1 overflow-hidden">{children}</main>
                <Sheet open={drawerOpen} onOpenChange={setDrawerOpen}>
                    <SheetContent side="left" className="w-72 p-0">
                        <SheetHeader className="border-b">
                            <SheetTitle>
                                {timeline ? t("appShell.libraryAndMonth") : t("appShell.navigation")}
                            </SheetTitle>
                            <SheetDescription className="sr-only">
                                {timeline ? t("appShell.timelineDescription") : t("appShell.browseDescription")}
                            </SheetDescription>
                        </SheetHeader>
                        <nav aria-label={t("appShell.libraryNav")} className="min-h-0 flex-1 overflow-hidden">
                            {left}
                        </nav>
                    </SheetContent>
                </Sheet>
            </div>
        );
    }

    return (
        <div className="flex h-dvh flex-col bg-background text-sm text-foreground">
            <Toolbar location={location} shelf={shelf} timeline={timeline} actions={actions} />
            <div className="flex min-h-0 flex-1">
                <nav
                    aria-label={t("appShell.libraryNav")}
                    className="shrink-0 overflow-hidden border-r bg-sidebar"
                    style={{ width: leftWidth.width }}
                >
                    {left}
                </nav>
                <ResizeHandle
                    label={timeline ? t("appShell.timelineWidth") : t("appShell.treeWidth")}
                    range={timeline ? TIMELINE_WIDTH : TREE_WIDTH}
                    width={leftWidth.width}
                    grows="right"
                    onResize={leftWidth.resize}
                    onCommit={leftWidth.commit}
                />
                <main className="min-w-0 flex-1 overflow-hidden">{children}</main>
                {panel !== undefined && (
                    <>
                        <ResizeHandle
                            label={t("appShell.infoWidth")}
                            range={INFO_PANEL_WIDTH}
                            width={panelWidth.width}
                            grows="left"
                            onResize={panelWidth.resize}
                            onCommit={panelWidth.commit}
                        />
                        <aside
                            aria-label={t("appShell.infoPanel")}
                            className="shrink-0 overflow-y-auto border-l"
                            style={{ width: panelWidth.width }}
                        >
                            {panel}
                        </aside>
                    </>
                )}
            </div>
            {footer}
            <ActivityPanel />
            <NewShelfDialogHost />
        </div>
    );
}
