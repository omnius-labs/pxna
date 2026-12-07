import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { type KeyboardEvent, type MouseEvent, type ReactNode, useEffect, useRef, useState } from "react";

import {
    INFO_PANEL_WIDTH,
    INFO_PANEL_WIDTH_KEY,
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

/// The tabs of the left area. The tab follows the screen: a Shelf screen is the Shelf tab, and every other screen is the Library tab.
type LeftTab = "library" | "shelf";

/// Set when a tab is pressed in the narrow drawer, and held until the screen it opens mounts its frame, however long the loaders take.
/// Anything the drawer does on its own (closing it, choosing a Shelf) clears it, and so does cancelling a navigation that the
/// discard question held back, so a navigation that never happens does not reopen the drawer on a later screen.
let keepDrawerOpen = false;

/// Forgets the request to keep the drawer open, for a navigation that was held back and then cancelled, such as by "Keep editing".
/// A held navigation that goes on keeps the request, so the drawer is open on its destination.
export function forgetDrawerRequest() {
    keepDrawerOpen = false;
}

/// The tabs "Library" and "Shelf" at the top of the left area. Each is a link: `/` opens the folder last opened, and `/shelves` the Shelf last opened.
/// The tab already open is not followed again, so pressing it changes nothing.
function LeftTabs({ active, narrow }: { active: LeftTab; narrow: boolean }) {
    const navigate = useNavigate();
    const refs = useRef<Record<LeftTab, HTMLAnchorElement | null>>({ library: null, shelf: null });
    const tabs: { id: LeftTab; label: string; href: string }[] = [
        { id: "library", label: t("appShell.libraryTab"), href: "/" },
        { id: "shelf", label: t("appShell.shelfTab"), href: "/shelves" },
    ];
    const follow = (event: MouseEvent<HTMLAnchorElement>, tab: (typeof tabs)[number]) => {
        if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        if (tab.id === active) return;
        if (narrow) keepDrawerOpen = true;
        void navigate({ href: tab.href });
    };
    // Arrow keys move the focus between the tabs, and Enter follows the focused one.
    const keyDown = (event: KeyboardEvent<HTMLAnchorElement>) => {
        if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
        event.preventDefault();
        const other = tabs.find((tab) => tab.id !== (event.currentTarget.dataset.tab as LeftTab));
        if (other !== undefined) refs.current[other.id]?.focus();
    };
    return (
        <div role="tablist" aria-label={t("appShell.tabs")} className="flex shrink-0 gap-1 border-b px-2 pt-2">
            {tabs.map((tab) => (
                <a
                    key={tab.id}
                    ref={(element) => {
                        refs.current[tab.id] = element;
                    }}
                    role="tab"
                    href={tab.href}
                    data-tab={tab.id}
                    aria-selected={tab.id === active}
                    tabIndex={tab.id === active ? 0 : -1}
                    onClick={(event) => follow(event, tab)}
                    onKeyDown={keyDown}
                    className={`-mb-px flex-1 rounded-t-md border border-b-0 px-3 py-1.5 text-center text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring ${tab.id === active ? "border-border bg-background font-semibold text-foreground" : "border-transparent text-muted-foreground hover:bg-sidebar-accent"}`}
                >
                    {tab.label}
                </a>
            ))}
        </div>
    );
}

interface AppShellProps {
    /// 今いる位置。ツリーで強調し、パンくずに出す。
    location?: BrowseLocation;
    /// The open Shelf. It is highlighted in the left area, its name replaces the breadcrumb, and on a narrow screen its field row is below the header.
    shelf?: ShelfChrome;
    /// ツールバーの右に並べる操作。
    actions?: ReactNode;
    children?: ReactNode;
    /// 内容の右に置くパネル。広い画面にだけ出す。
    panel?: ReactNode;
    /// 下のステータスバー。狭い画面には出さない。
    footer?: ReactNode;
    /// Opens the search bar of the listing. Absent while the screen has no listing to search.
    onSearch?: () => void;
}

/// ツールバー、左の領域、右の内容、下のステータスバーを持つ画面の外枠。左の領域は、タブ「Library」（ツリー）と「Shelf」（Shelf の一覧と条件パネル）で切り替える。
/// 狭い画面では、左の領域を同じタブを持つドロワーに畳み、ステータスバーを出さない。
/// The frame is the containing block of absolutely positioned descendants that have no nearer one, such as `sr-only` legends, and clips them,
/// so that one placed below a scrolled area does not make the page itself scroll. `overflow-clip` is not a scroll container, so focus cannot scroll it either.
export function AppShell({ location, shelf, actions, children, panel, footer, onSearch }: AppShellProps) {
    const narrow = useNarrowScreen();
    // The drawer opens first when the tab was just switched in it, and when the Shelf is waiting for conditions to be entered.
    const [drawerOpen, setDrawerOpen] = useState(() => keepDrawerOpen || shelf?.entering === true);
    useEffect(() => {
        keepDrawerOpen = false;
    }, []);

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
    const panelWidth = usePanelWidth(INFO_PANEL_WIDTH_KEY, INFO_PANEL_WIDTH);
    const leftWidth = treeWidth;
    const changeDrawer = (open: boolean) => {
        keepDrawerOpen = false;
        setDrawerOpen(open);
    };
    const closeDrawer = () => changeDrawer(false);
    const tab: LeftTab = shelf !== undefined ? "shelf" : "library";
    const left = (
        <div className="flex h-full flex-col">
            <LeftTabs active={tab} narrow={narrow} />
            {tab === "library" ? (
                <section role="tabpanel" aria-label={t("appShell.libraryTab")} className="min-h-0 flex-1 pt-1">
                    <Tree location={location} />
                </section>
            ) : (
                <div role="tabpanel" aria-label={t("appShell.shelfTab")} className="flex min-h-0 flex-1 flex-col">
                    <div className="relative min-h-0 flex-1 overflow-y-auto">
                        <ShelfList
                            currentId={shelf?.id}
                            months={
                                shelf?.months && {
                                    ...shelf.months,
                                    onSelectMonth: (month) => {
                                        closeDrawer();
                                        shelf.months?.onSelectMonth(month);
                                    },
                                }
                            }
                            nodes={
                                shelf?.nodes && {
                                    ...shelf.nodes,
                                    onSelect: (node) => {
                                        closeDrawer();
                                        shelf.nodes?.onSelect(node);
                                    },
                                }
                            }
                            onOpen={closeDrawer}
                        />
                    </div>
                    {shelf?.panel}
                </div>
            )}
        </div>
    );

    if (narrow) {
        return (
            <div className="relative flex h-dvh flex-col overflow-clip bg-background text-sm text-foreground">
                <NarrowHeader
                    location={location}
                    shelf={shelf}
                    actions={actions}
                    onOpenTree={() => setDrawerOpen(true)}
                    onSearch={onSearch}
                />
                <main className="min-h-0 flex-1 overflow-hidden">{children}</main>
                <Sheet open={drawerOpen} onOpenChange={changeDrawer}>
                    <SheetContent side="left" className="w-72 p-0">
                        <SheetHeader className="border-b">
                            <SheetTitle>{t("appShell.navigation")}</SheetTitle>
                            <SheetDescription className="sr-only">{t("appShell.browseDescription")}</SheetDescription>
                        </SheetHeader>
                        <nav aria-label={t("appShell.navigation")} className="min-h-0 flex-1 overflow-hidden">
                            {left}
                        </nav>
                    </SheetContent>
                </Sheet>
            </div>
        );
    }

    return (
        <div className="relative flex h-dvh flex-col overflow-clip bg-background text-sm text-foreground">
            <Toolbar location={location} shelf={shelf} actions={actions} onSearch={onSearch} />
            <div className="flex min-h-0 flex-1">
                <nav
                    aria-label={t("appShell.navigation")}
                    className="shrink-0 overflow-hidden border-r bg-sidebar"
                    style={{ width: leftWidth.width }}
                >
                    {left}
                </nav>
                <ResizeHandle
                    label={t("appShell.treeWidth")}
                    range={TREE_WIDTH}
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
