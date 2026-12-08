import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { ChevronLeft, LogOut, Menu, Search, User } from "lucide-react";
import type { MouseEvent, ReactNode } from "react";
import { ApiError } from "../api/client";
import { currentUserQuery, logout } from "../auth/session";
import { breadcrumbs, parentLocation } from "../library/breadcrumb";
import { toastError } from "../library/notify";
import { librariesQuery } from "../library/queries";
import type { ShelfCrumb } from "../library/shelfBreadcrumb";
import { type BrowseLocation, browseHref, pathSegments } from "../location";
import { BrowseLink } from "./BrowseLink";
import type { ShelfMonthsProps } from "./ShelfMonths";
import type { ShelfNodesProps } from "./ShelfTree";
import {
    Breadcrumb,
    BreadcrumbItem,
    BreadcrumbLink,
    BreadcrumbList,
    BreadcrumbPage,
    BreadcrumbSeparator,
} from "./ui/breadcrumb";
import { Button } from "./ui/button";
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from "./ui/dropdown-menu";

/// What the Shelf screen gives the frame.
export interface ShelfChrome {
    /// The saved Shelf's id, highlighted in the left area. Absent while the Shelf is not yet read.
    id?: string;
    /// The name shown in place of the breadcrumb on a narrow screen.
    title: string;
    /// The wide screen's breadcrumb: the Shelf, its start, and the path from that start.
    crumbs?: readonly ShelfCrumb[];
    /// The conditions panel, below the list of Shelves in the Shelf tab and at the bottom of the narrow drawer.
    panel?: ReactNode;
    /// Whether the conditions are still to be entered: a narrow screen opens the drawer, which holds the panel.
    entering?: boolean;
    /// In the timeline Layout, the years and months shown under the Shelf in the left area.
    months?: ShelfMonthsProps;
    /// For a normal Shelf, the folders and archives shown as a tree under it in the left area.
    nodes?: ShelfNodesProps;
}

interface ToolbarProps {
    /// 今いる位置。Library を選ぶ前は `undefined`。
    location?: BrowseLocation;
    /// The open Shelf. A wide screen shows no breadcrumb, and a narrow screen shows its name in place of the current folder.
    shelf?: ShelfChrome;
    /// 表示の操作など、ツールバーの右に並べる操作。
    actions?: ReactNode;
    /// 狭い画面でだけ使う、ツリーのドロワーを開く操作。
    onOpenTree?: () => void;
    /// Opens the search bar of the listing. Absent while the screen has no listing to search, which disables the button.
    onSearch?: (() => void) | undefined;
}

/// 広い画面のツールバー。パンくず、検索、操作、ユーザのメニューを並べる。
/// 今の Library と Shelf は左の領域の強調で分かるので、Library の名前と表示の名前は文字で出さない。
export function Toolbar({ location, shelf, actions, onSearch }: ToolbarProps) {
    return (
        <header className="flex h-12 shrink-0 items-center gap-2 border-b px-3">
            <div className="flex shrink-0 items-center gap-2">
                <div className="flex size-7 items-center justify-center rounded-lg bg-primary text-sm font-bold text-primary-foreground">
                    P
                </div>
                <span className="font-heading text-sm font-semibold tracking-tight">Pxna</span>
            </div>
            {shelf?.crumbs !== undefined ? (
                <ShelfBreadcrumb crumbs={shelf.crumbs} />
            ) : (
                location !== undefined && !shelf && <PathBreadcrumb location={location} />
            )}
            <div className="ml-auto flex items-center gap-1">
                <SearchButton onSearch={onSearch} />
                {actions}
                <UserMenu />
            </div>
        </header>
    );
}

/// 狭い画面のヘッダー。ドロワーを開く操作、1 つ上のフォルダへの操作、今のフォルダの名前と、操作を並べる。
/// In a Shelf, the header shows the Shelf's name; its conditions are in the drawer.
export function NarrowHeader({ location, shelf, actions, onOpenTree, onSearch }: ToolbarProps) {
    const navigate = useNavigate();
    const parent = location === undefined ? undefined : parentLocation(location);
    const libraryId = location?.libraryId;
    const libraryName = useLibraryName(libraryId);
    const segments = location === undefined ? [] : pathSegments(location.path);
    const title = shelf ? shelf.title : (segments.at(-1) ?? libraryName);
    const trail = shelf ? "" : segments.length > 0 ? [libraryName, ...segments.slice(0, -1)].join(" / ") : "";

    return (
        <header className="flex h-12 shrink-0 items-center gap-1 border-b px-1.5 [&_button]:size-11">
            <Button variant="ghost" size="icon" aria-label={t("appShell.navigation")} onClick={onOpenTree}>
                <Menu />
            </Button>
            {!shelf && (
                <Button
                    variant="ghost"
                    size="icon"
                    aria-label={t("toolbar.up")}
                    disabled={parent === undefined}
                    onClick={() => parent !== undefined && void navigate({ href: browseHref(parent) })}
                >
                    <ChevronLeft />
                </Button>
            )}
            <div className="min-w-0 flex-1">
                <p className="truncate text-sm font-semibold">{title}</p>
                {trail !== "" && <p className="truncate text-[11px] text-muted-foreground">{trail}</p>}
            </div>
            <SearchButton onSearch={onSearch} />
            {actions}
            <UserMenu />
        </header>
    );
}

/// Opens the search bar above the listing, which folder view and a Shelf have. It does not stay marked while a search is open: the bar itself shows the search.
function SearchButton({ onSearch }: { onSearch: (() => void) | undefined }) {
    return (
        <Button
            variant="ghost"
            size="icon"
            aria-label={t("common.search")}
            title={t("common.search")}
            disabled={onSearch === undefined}
            onClick={onSearch}
        >
            <Search />
        </Button>
    );
}

function useLibraryName(libraryId: string | undefined): string {
    const libraries = useQuery(librariesQuery);
    return libraries.data?.find((library) => library.id === libraryId)?.name ?? libraryId ?? "Pxna";
}

/// Library の直下から今のフォルダまでの経路。最後の項目だけが現在の位置で、ほかは移動できる。Library のルートでは何も出さない。
function PathBreadcrumb({ location }: { location: BrowseLocation }) {
    const crumbs = breadcrumbs(location);
    if (crumbs.length === 0) return null;
    return (
        <Breadcrumb className="min-w-0">
            <BreadcrumbList className="flex-nowrap">
                {crumbs.map((crumb, index) => {
                    const last = index === crumbs.length - 1;
                    return (
                        <span key={crumb.location.path} className="contents">
                            <BreadcrumbItem className={last ? "min-w-0" : undefined}>
                                {last ? (
                                    <BreadcrumbPage className="truncate font-medium">{crumb.label}</BreadcrumbPage>
                                ) : (
                                    <BreadcrumbLink asChild>
                                        <BrowseLink location={crumb.location}>{crumb.label}</BrowseLink>
                                    </BreadcrumbLink>
                                )}
                            </BreadcrumbItem>
                            {!last && <BreadcrumbSeparator />}
                        </span>
                    );
                })}
            </BreadcrumbList>
        </Breadcrumb>
    );
}

/// The wide screen's breadcrumb of a Shelf. Each item before the last moves to that place.
function ShelfBreadcrumb({ crumbs }: { crumbs: readonly ShelfCrumb[] }) {
    const navigate = useNavigate();
    const follow = (event: MouseEvent<HTMLAnchorElement>, href: string) => {
        if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        void navigate({ href });
    };
    return (
        <Breadcrumb className="min-w-0">
            <BreadcrumbList className="flex-nowrap">
                {crumbs.map((crumb, index) => {
                    const last = index === crumbs.length - 1;
                    return (
                        <span key={`${index}:${crumb.label}`} className="contents">
                            <BreadcrumbItem className={last ? "min-w-0" : undefined}>
                                {last || crumb.href === undefined ? (
                                    <BreadcrumbPage className="truncate font-medium">{crumb.label}</BreadcrumbPage>
                                ) : (
                                    <BreadcrumbLink asChild>
                                        <a href={crumb.href} onClick={(event) => follow(event, crumb.href ?? "")}>
                                            {crumb.label}
                                        </a>
                                    </BreadcrumbLink>
                                )}
                            </BreadcrumbItem>
                            {!last && <BreadcrumbSeparator />}
                        </span>
                    );
                })}
            </BreadcrumbList>
        </Breadcrumb>
    );
}

/// ユーザ名と、ログアウトを持つメニュー。
function UserMenu() {
    const me = useQuery(currentUserQuery);
    const navigate = useNavigate();
    const queryClient = useQueryClient();
    const toLogin = () => navigate({ to: "/login", search: {}, replace: true });
    const signOut = useMutation({
        mutationFn: () => logout(queryClient),
        onSuccess: toLogin,
        // セッションがすでに失効していれば、ログアウトできたのと同じ状態である。
        onError: async (error) => {
            if (error instanceof ApiError && error.unauthorized) {
                queryClient.clear();
                await toLogin();
                return;
            }
            toastError(t("toolbar.logoutFailed"));
        },
    });

    return (
        <DropdownMenu>
            <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="icon" aria-label={t("toolbar.user")}>
                    <User />
                </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-48">
                <DropdownMenuLabel className="truncate">{me.data?.user.username}</DropdownMenuLabel>
                <DropdownMenuSeparator />
                <DropdownMenuItem disabled={signOut.isPending} onSelect={() => signOut.mutate()}>
                    <LogOut />
                    {t("toolbar.logout")}
                </DropdownMenuItem>
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
