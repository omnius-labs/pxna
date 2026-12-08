import { type UseQueryResult, useQuery, useQueryClient } from "@tanstack/react-query";
import { useBlocker, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { t } from "i18next";
import { RefreshCw } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AppShell, forgetDrawerRequest } from "../components/AppShell";
import { DeleteDialog, type DeleteTarget } from "../components/DeleteDialog";
import { EntryToolbar } from "../components/EntryMenu";
import { Grid } from "../components/Grid";
import { InfoPanel, InfoPanelToggle } from "../components/InfoPanel";
import { List } from "../components/List";
import { LoadFailure } from "../components/LoadFailure";
import { EntryNameDialog } from "../components/NameDialog";
import { SearchBar } from "../components/SearchBar";
import { SettingsMenu } from "../components/SettingsMenu";
import { ShelfConditionsPanel } from "../components/ShelfConditionsPanel";
import type { ShelfNodesProps } from "../components/ShelfTree";
import { StatusBar } from "../components/StatusBar";
import { TimelineGrid } from "../components/TimelineGrid";
import { UploadButton } from "../components/UploadButton";
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from "../components/ui/alert-dialog";
import { Button } from "../components/ui/button";
import { TimelineViewer, Viewer } from "../components/Viewer";
import { EntryActionContext, type EntryEditing } from "../library/actionContext";
import { useClipboard } from "../library/clipboard";
import { takePanelUnfold } from "../library/conditionsPanel";
import { type Entry, entryKind, entryPlace, isFolderLike } from "../library/entries";
import { canMutate } from "../library/entryActions";
import { type ArchiveOpen, useArchiveOpening } from "../library/folderSettings";
import { useInfoPanel } from "../library/infoPanel";
import type { ListingSource } from "../library/listing";
import { toastError } from "../library/notify";
import { type SortPreference, useNarrowScreen, usePreferences } from "../library/preferences";
import { folderQuery, librariesQuery } from "../library/queries";
import { emptySelection, type Selection, selectionBytes } from "../library/selection";
import { shelfCrumbs } from "../library/shelfBreadcrumb";
import { rememberShelf } from "../library/shelfReturn";
import {
    replaceShelf,
    resolveShelfDisplay,
    type SearchOffer,
    type ShelfListing,
    type ShelfType,
    type ShelfValue,
    savedShelfValue,
    searchOffer,
    shelfConditionsOf,
    shelfInput,
    shelfListing,
    shelvesQuery,
    withConditions,
    withShelfType,
} from "../library/shelves";
import { clipboardCommand, isTypingTarget } from "../library/shortcuts";
import {
    locationLibraries,
    refreshTimeline,
    startTimelineScan,
    type TimelineAnchor,
    type TimelineSource,
    timelineMonthsQuery,
    timelineStatusQuery,
    useTimelineStore,
} from "../library/timeline";
import { useTransfer } from "../library/transfer";
import type { SelectionProgress } from "../library/useEntryInteraction";
import { shelfPlace, useSearchBar } from "../library/useSearchBar";
import {
    browseHref,
    CROSS_LIBRARY_SCOPE,
    entryAddress,
    parentPath,
    parseLocationParam,
    relativePath,
    type SearchConditions,
    type ShelfConditions,
    type ShelfLocation,
    searchConditions,
    shelfHref,
    viewKey,
} from "../location";
import { fileContentUrl } from "../viewer/urls";

/// A change from the settings menu or the list's sort headings: the values of the set in use, the sort, and how an archive opens.
export interface DisplayPatch {
    view?: "grid" | "list";
    tileSize?: number;
    thumbnailShape?: "crop" | "fit";
    sort?: SortPreference;
    archiveOpen?: ArchiveOpen;
}

/// A Shelf at `/shelves/{id}`, whose conditions and display values are read from the daemon, and a search in its query.
export function SavedShelfPage() {
    const { id } = useParams({ from: "/authed/shelves/$id" });
    const search = useSearch({ from: "/authed/shelves/$id" });
    const shelves = useQuery(shelvesQuery);
    const libraries = useQuery(librariesQuery);
    if (libraries.data === undefined) return <LibrariesPending libraries={libraries} />;
    const shelf = shelves.data?.shelves.find((candidate) => candidate.id === id);
    if (shelf === undefined) {
        return (
            <AppShell shelf={{ id, title: t("shelf.heading") }}>
                {shelves.isError ? (
                    <LoadFailure
                        error={shelves.error}
                        label={t("shelf.loadFailed")}
                        onRetry={() => void shelves.refetch()}
                    />
                ) : (
                    <p className="p-4 text-muted-foreground">
                        {shelves.data === undefined ? t("common.loading") : t("shelf.notFound")}
                    </p>
                )}
            </AppShell>
        );
    }
    return (
        <SavedShelfScreen
            key={id}
            id={id}
            value={savedShelfValue(shelf)}
            name={shelf.name}
            view={search.view}
            month={search.month}
            node={search.node === undefined ? undefined : parseLocationParam(search.node)}
            search={searchConditions(search, shelf.type === "timeline" ? "timelineShelf" : "normalShelf")}
        />
    );
}

/// A change of a saved Shelf applies to the listing at once and is held as a draft of the whole value until it is saved or reverted.
/// Leaving the Shelf with a draft asks whether to discard it; moving the viewer within the Shelf does not.
function SavedShelfScreen({
    id,
    value,
    name,
    view,
    month,
    node,
    search,
}: {
    id: string;
    value: ShelfValue;
    name: string;
    view?: string;
    month?: string;
    /// The folder or archive of the Shelf's tree that the listing starts from, instead of the Shelf's locations.
    node?: ShelfLocation | undefined;
    /// The search in the URL, or `undefined` while it has none. It narrows what the Shelf's row or the node lists and is never part of the draft.
    search?: SearchConditions | undefined;
}) {
    const navigate = useNavigate();
    const client = useQueryClient();
    const libraries = useQuery(librariesQuery);
    const libraryIds = (libraries.data ?? []).map((library) => library.id);
    const narrow = useNarrowScreen();
    const [draft, setDraft] = useState<ShelfValue>();
    const [saving, setSaving] = useState(false);
    const current = draft ?? value;
    const changed = draft !== undefined && !sameShelfValue(draft, value);
    // A Shelf just created shows its conditions panel unfolded, which is asked for once.
    const [unfold] = useState(() => takePanelUnfold(id));
    // A node lists from itself with the Shelf's other conditions, and only a normal Shelf has them.
    const listedNode = current.type === "normal" ? node : undefined;
    // The node and the search build the Scope and the Filter sent to `listEntries`; the Shelf keeps its own value for the panel.
    const listed = shelfListing(current, listedNode, search);
    const searchBar = useSearchBar({
        place: shelfPlace(id, listedNode === undefined ? undefined : `${listedNode.libraryId}:${listedNode.path}`),
        search,
        narrow,
        write: (next) => void navigate({ href: shelfHref(id, undefined, undefined, listedNode, next), replace: true }),
    });
    // The Shelf tab opens the Shelf last opened.
    useEffect(() => rememberShelf(id), [id]);

    // The blocker is registered again whenever its functions change, so they read the latest state through a ref.
    const changedRef = useRef(changed);
    changedRef.current = changed;
    const shouldBlockFn = useCallback(
        ({ current: from, next }: { current: { routeId: string }; next: { routeId: string; params: unknown } }) =>
            changedRef.current && !(next.routeId === from.routeId && (next.params as { id?: string }).id === id),
        [id],
    );
    const blocker = useBlocker({ shouldBlockFn, enableBeforeUnload: false, withResolver: true });
    // Reloading and closing the tab are asked about by the browser, as during uploads.
    useEffect(() => {
        if (!changed) return;
        const beforeUnload = (event: BeforeUnloadEvent) => {
            event.preventDefault();
            event.returnValue = "";
        };
        window.addEventListener("beforeunload", beforeUnload);
        return () => window.removeEventListener("beforeunload", beforeUnload);
    }, [changed]);

    const save = async () => {
        if (draft === undefined || saving) return;
        setSaving(true);
        try {
            await replaceShelf(client, id, shelfInput(name, draft));
            setDraft(undefined);
        } catch {
            toastError(t("shelf.saveFailed"));
        } finally {
            setSaving(false);
        }
    };

    return (
        <>
            <ShelfScreen
                id={id}
                title={name}
                value={current}
                listing={listed}
                conditions={shelfConditionsOf(current)}
                unfold={unfold}
                search={{ bar: searchBar, search, offer: searchOffer(current.filter) }}
                onConditionsChange={(next) => {
                    setDraft(withConditions(current, next, libraryIds));
                    if (view !== undefined)
                        void navigate({ href: shelfHref(id, undefined, undefined, listedNode, search), replace: true });
                }}
                type={current.type}
                onTypeChange={(type) => {
                    setDraft(withShelfType(current, type));
                    // A timeline Shelf has no tree, so the node is dropped. A normal Shelf has no months, so the month is dropped.
                    if (type === "timeline" ? node !== undefined : month !== undefined)
                        void navigate({
                            href: shelfHref(id, undefined, undefined, type === "timeline" ? undefined : node, search),
                            replace: true,
                        });
                }}
                onDisplayChange={(patch) => setDraft(withDisplay(current, patch, narrow))}
                nodes={
                    current.type === "normal"
                        ? {
                              locations: current.scope.locations,
                              excludePatterns: current.scope.excludePatterns ?? [],
                              node: listedNode,
                              onSelect: (selected) =>
                                  void navigate({ href: shelfHref(id, undefined, undefined, selected) }),
                          }
                        : undefined
                }
                actions={
                    changed ? (
                        <>
                            <Button size="sm" variant="outline" disabled={saving} onClick={() => setDraft(undefined)}>
                                {t("shelf.revert")}
                            </Button>
                            <Button size="sm" disabled={saving} onClick={() => void save()}>
                                {t("shelf.save")}
                            </Button>
                        </>
                    ) : undefined
                }
                view={view}
                viewHref={(next) => shelfHref(id, next, month, listedNode, search)}
                month={month}
                monthHref={(next, nextView) => shelfHref(id, nextView, next, listedNode, search)}
            />
            <AlertDialog open={blocker.status === "blocked"}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{t("shelf.discardTitle")}</AlertDialogTitle>
                        <AlertDialogDescription>{t("shelf.discardDescription")}</AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel
                            onClick={() => {
                                forgetDrawerRequest();
                                blocker.reset?.();
                            }}
                        >
                            {t("shelf.keep")}
                        </AlertDialogCancel>
                        <AlertDialogAction onClick={() => blocker.proceed?.()}>{t("shelf.discard")}</AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}

/// Whether two Shelf values list the same and look the same, ignoring how absent values are written.
function sameShelfValue(a: ShelfValue, b: ShelfValue): boolean {
    const form = (value: ShelfValue) => JSON.stringify([value.type, shelfConditionsOf(value), compact(value.display)]);
    return form(a) === form(b);
}

/// The value without absent fields and empty objects, so that `{}` and a missing set compare equal.
function compact(value: unknown): unknown {
    if (Array.isArray(value)) return value.map(compact);
    if (value === null || typeof value !== "object") return value;
    const entries = Object.entries(value)
        .map(([key, item]) => [key, compact(item)] as const)
        .filter(
            ([, item]) =>
                item !== undefined &&
                !(typeof item === "object" && item !== null && !Array.isArray(item) && Object.keys(item).length === 0),
        );
    return entries.length === 0 ? undefined : Object.fromEntries(entries.sort(([x], [y]) => x.localeCompare(y)));
}

/// The value with a change of the settings menu applied to the set in use, or to the sort.
function withDisplay(value: ShelfValue, patch: DisplayPatch, narrow: boolean): ShelfValue {
    const { sort, archiveOpen, ...setPatch } = patch;
    const key = narrow ? "narrow" : "wide";
    return {
        ...value,
        display: {
            ...value.display,
            ...(Object.keys(setPatch).length === 0 ? {} : { [key]: { ...value.display[key], ...setPatch } }),
            ...(sort === undefined ? {} : { sort }),
            ...(archiveOpen === undefined ? {} : { archiveOpen }),
        },
    };
}

/// `/shelves` when there is no Shelf to open: the Shelf tab with the button that creates one, and an empty listing.
export function ShelvesPage() {
    return (
        <AppShell shelf={{ title: t("shelf.heading") }}>
            <p className="p-4 text-muted-foreground">{t("shelf.createHint")}</p>
        </AppShell>
    );
}

function LibrariesPending({ libraries }: { libraries: UseQueryResult<unknown> }) {
    return (
        <AppShell shelf={{ title: t("shelf.heading") }}>
            {libraries.isError ? (
                <LoadFailure
                    error={libraries.error}
                    label={t("common.librariesNotFound")}
                    onRetry={() => void libraries.refetch()}
                />
            ) : (
                <p className="p-4 text-muted-foreground">{t("common.librariesLoading")}</p>
            )}
        </AppShell>
    );
}

/// The search bar of a Shelf's listing: its state, the search in the URL, and what the Shelf's Filter leaves to the bar.
interface ShelfSearch {
    bar: ReturnType<typeof useSearchBar>;
    search: SearchConditions | undefined;
    offer: SearchOffer;
}

interface ShelfScreenProps {
    /// The Shelf's id, highlighted in the left area.
    id: string;
    title: string;
    /// The Shelf's own value, which decides its type and display.
    value: ShelfValue;
    /// The Scope and the Filter sent to `listEntries`, with the node and the search applied.
    listing: ShelfListing;
    /// The conditions the panel shows.
    conditions: ShelfConditions;
    onConditionsChange: (next: ShelfConditions) => void;
    search: ShelfSearch;
    /// The Shelf type the panel shows, and its change.
    type: ShelfType;
    onTypeChange: (type: ShelfType) => void;
    /// Whether the conditions panel is shown unfolded, which a Shelf just created asks for.
    unfold?: boolean;
    /// For a normal Shelf, the tree under its row, and where its node and context menu lead.
    nodes?: ShelfNodesProps | undefined;
    /// A change from the settings menu or the list's sort headings, which goes into the Shelf instead of the display preferences.
    onDisplayChange: (patch: DisplayPatch) => void;
    /// The save controls at the end of the conditions panel.
    actions?: ReactNode;
    /// The Entry open in the viewer, as the Library id followed by the Library-relative path.
    view?: string;
    viewHref: (view: string | undefined) => string;
    /// In the timeline Layout, the month in the URL (`YYYY-MM`).
    month?: string;
    monthHref: (month: string | undefined, view: string | undefined) => string;
}

/// A Shelf's listing, with its conditions in the panel of the left area. A Shelf spans Libraries, so its Entries are told apart by keys that include the Library.
function ShelfScreen({
    id,
    title,
    value,
    listing,
    conditions,
    onConditionsChange,
    search,
    type,
    onTypeChange,
    unfold,
    nodes,
    onDisplayChange,
    actions,
    view,
    viewHref,
    month,
    monthHref,
}: ShelfScreenProps) {
    const navigate = useNavigate();
    const libraries = useQuery(librariesQuery);
    const { preferences, set, narrow, updateSet } = usePreferences();
    const infoPanel = useInfoPanel();
    const clipboard = useClipboard();
    const transfer = useTransfer();

    const libraryList = libraries.data ?? [];
    const readonlyLibraries = new Set(libraryList.filter((library) => library.readonly).map((library) => library.id));
    const isReadonlyLibrary = (libraryId: string) => !libraries.data || readonlyLibraries.has(libraryId);
    const display = resolveShelfDisplay(preferences, value.display, narrow);
    // In a normal Shelf, an archive that opens as a folder moves to it as a node, as a folder does.
    const archives = useArchiveOpening(
        value.display.archiveOpen,
        nodes === undefined ? undefined : (libraryId, path) => nodes.onSelect({ libraryId, path }),
    );
    // The Shelf type decides the timeline Layout; the other Shelves list in the grid or the list.
    const layout = type === "timeline" ? "timeline" : display.layout;
    const sort = display.sort;
    const crumbs = shelfCrumbs({
        id,
        name: title,
        locations: value.scope.locations,
        node: nodes?.node,
        libraryNames: new Map(libraryList.map((library) => [library.id, library.name])),
    });
    const source: ListingSource = { kind: "shelf", scope: listing.scope, filter: listing.filter };
    const timelineSource = useMemo(
        () => ({ scope: listing.scope, filter: listing.filter }),
        [listing.scope, listing.filter],
    );
    const timeline = useShelfTimeline({
        enabled: layout === "timeline",
        source: timelineSource,
        month,
        view,
        monthHref,
    });

    const [selection, setSelection] = useState<Selection>(emptySelection);
    const [editing, setEditing] = useState<EntryEditing>();
    const [deletion, setDeletion] = useState<DeleteTarget>();
    const [totalCount, setTotalCount] = useState<number>();
    const [progress, setProgress] = useState<SelectionProgress>();
    // A change of the conditions or the Layout drops the selection and what was read. Correct it while drawing, because correcting it in an effect redraws twice.
    const viewState = JSON.stringify([
        listing.scope,
        listing.filter,
        // The search's own conditions count, though joining can leave the Filter as it was, as a tag the Shelf already has does.
        search.search ?? null,
        layout,
        layout === "timeline" ? timeline.rangeKey : "",
    ]);
    const [seenView, setSeenView] = useState(viewState);
    if (viewState !== seenView) {
        setSeenView(viewState);
        setSelection(emptySelection);
        setEditing(undefined);
        setDeletion(undefined);
        setTotalCount(undefined);
        setProgress(undefined);
    }
    const sortKey = `${sort.key}:${sort.order}`;
    const [seenSort, setSeenSort] = useState(sortKey);
    if (sortKey !== seenSort) {
        setSeenSort(sortKey);
        setSelection(viewState !== seenView ? emptySelection : { ...selection, anchor: undefined });
    }
    if (narrow && (editing || deletion)) {
        setEditing(undefined);
        setDeletion(undefined);
    }
    const finish = useCallback(() => setEditing(undefined), []);

    // The open node of a normal Shelf is its current folder, where new folder, paste, and upload go. The Shelf's row and a timeline Shelf have none.
    const destination = nodes?.node;
    const destinationFolder = useQuery({
        ...folderQuery(destination?.libraryId ?? "", destination?.path ?? "/"),
        enabled: !narrow && destination !== undefined,
    });
    const canCreate =
        !narrow &&
        destination !== undefined &&
        destinationFolder.isSuccess &&
        // A refetch that fails keeps the old data and the success status until its retries end, so a failed attempt since the last success counts.
        destinationFolder.failureReason === null &&
        canMutate({ readonly: isReadonlyLibrary(destination.libraryId) }, destinationFolder.data);
    const create = useCallback(() => {
        if (canCreate && destination)
            setEditing({ type: "create", parent: destination.path, libraryId: destination.libraryId });
    }, [canCreate, destination]);

    // No change is offered while a selected Entry is in a read-only Library. A selection that spans Libraries is changed with one request per Library.
    const libraryReadonly = [...selection.items.keys()].some((key) =>
        isReadonlyLibrary(entryAddress(CROSS_LIBRARY_SCOPE, key).libraryId),
    );
    const canRename =
        !narrow &&
        !libraryReadonly &&
        selection.items.size === 1 &&
        [...selection.items.values()].every((item) => !item.readonly);
    const rename = useCallback(() => {
        if (!canRename) return;
        const entry = [...selection.items][0];
        if (!entry) return;
        const [path, item] = entry;
        setEditing({ type: "rename", path, folder: item.folder });
    }, [canRename, selection.items]);
    const canDelete =
        !narrow &&
        !libraryReadonly &&
        selection.items.size > 0 &&
        [...selection.items.values()].every((item) => !item.readonly);
    const requestDelete = useCallback(() => {
        if (canDelete) setDeletion({ libraryId: CROSS_LIBRARY_SCOPE, items: new Map(selection.items) });
    }, [canDelete, selection.items]);
    const cut = useCallback(() => {
        if (canDelete) clipboard.store?.write("cut", CROSS_LIBRARY_SCOPE, selection.items);
    }, [canDelete, clipboard.store, selection.items]);
    const copy = useCallback(
        () => clipboard.store?.write("copy", CROSS_LIBRARY_SCOPE, selection.items),
        [clipboard.store, selection.items],
    );

    // Opens the parent folder of the one selected Entry in folder view, selecting and showing that Entry.
    const reveal = useCallback(() => {
        const only = selection.items.size === 1 ? [...selection.items.keys()][0] : undefined;
        if (only === undefined) return;
        const { libraryId, path } = entryAddress(CROSS_LIBRARY_SCOPE, only);
        void navigate({ href: browseHref({ libraryId, path: parentPath(path), reveal: path.split("/").at(-1) }) });
    }, [selection.items, navigate]);

    useEffect(() => {
        const keyDown = (event: globalThis.KeyboardEvent) => {
            if (
                narrow ||
                isTypingTarget(event.target) ||
                document.querySelector('[role="dialog"], [role="alertdialog"]')
            )
                return;
            const command = clipboardCommand(event);
            if (command === "paste" && canCreate && destination && transfer?.canPaste) {
                event.preventDefault();
                void transfer.paste(destination);
            } else if (
                event.altKey &&
                event.shiftKey &&
                !event.metaKey &&
                !event.ctrlKey &&
                event.code === "KeyN" &&
                canCreate
            ) {
                event.preventDefault();
                create();
            } else if (
                (command === "cut" || command === "copy") &&
                selection.items.size > 0 &&
                (command === "copy" || canDelete)
            ) {
                event.preventDefault();
                if (command === "cut") cut();
                else copy();
            } else if (
                (event.key === "Delete" || ((event.metaKey || event.ctrlKey) && event.key === "Backspace")) &&
                canDelete
            ) {
                event.preventDefault();
                requestDelete();
            } else if (event.key === "F2" && canRename) {
                event.preventDefault();
                rename();
            }
        };
        window.addEventListener("keydown", keyDown);
        return () => window.removeEventListener("keydown", keyDown);
    }, [
        narrow,
        canDelete,
        canRename,
        requestDelete,
        rename,
        selection.items.size,
        cut,
        copy,
        canCreate,
        create,
        destination,
        transfer,
    ]);

    const selectedFile = selection.items.size === 1 ? [...selection.items][0] : undefined;
    const downloadHref =
        selectedFile && !selectedFile[1].folder ? fileContentUrl(CROSS_LIBRARY_SCOPE, selectedFile[0]) : undefined;
    const selectedBytes = selectionBytes(selection);

    // A folder or an archive is opened in folder view. An image or a video opens in the viewer, pushing onto history; moving and closing in the viewer do not.
    const open = (entry: Entry) => {
        if (entryKind(entry) === "archive") {
            const { libraryId, path } = entryAddress(CROSS_LIBRARY_SCOPE, entry.path);
            void archives.open(libraryId, path);
        } else if (isFolderLike(entry)) {
            const { libraryId, path } = entryAddress(CROSS_LIBRARY_SCOPE, entry.path);
            // A normal Shelf moves to the folder as a node, which keeps its conditions; a timeline Shelf has no tree and opens it in folder view.
            if (nodes !== undefined) nodes.onSelect({ libraryId, path });
            else void navigate({ href: browseHref({ libraryId, path }) });
        } else if (entryKind(entry) === "image" || entryKind(entry) === "video") {
            void navigate({ href: viewHref(relativePath("/", entry.path)) });
        }
    };
    const changeView = (name: string | undefined) => void navigate({ href: viewHref(name), replace: true });

    // The parent folder shown while a Shelf reads descendants or has locations in several Libraries: relative to the location when there is one location, or else the Library name followed by the Library-relative path.
    const locations = listing.scope.locations;
    const place = (() => {
        const severalLibraries = new Set(locations.map((location) => location.libraryId)).size > 1;
        if (!listing.scope.recursive && !severalLibraries) return undefined;
        const names = new Map(libraryList.map((library) => [library.id, library.name]));
        const only = locations.length === 1 ? locations[0] : undefined;
        return (entry: Entry) => {
            const address = entryAddress(CROSS_LIBRARY_SCOPE, entry.path);
            if (only !== undefined) return entryPlace(only.path, { ...entry, path: address.path });
            const parent = parentPath(address.path);
            return `${names.get(address.libraryId) ?? address.libraryId}${parent === "/" ? "" : parent}`;
        };
    })();

    const listingKey = `${viewState}:${sortKey}`;
    return (
        <EntryActionContext.Provider
            value={{
                libraryId: CROSS_LIBRARY_SCOPE,
                archives,
                libraryReadonly,
                narrow,
                canCreate,
                selection,
                setSelection,
                editing,
                create,
                cut,
                copy,
                rename,
                downloadHref,
                delete: requestDelete,
                finish,
                crossLibrary: true,
                ...(destination === undefined ? {} : { destination }),
                readonlyLibrary: isReadonlyLibrary,
                drag: nodes !== undefined,
                reveal,
            }}
        >
            <AppShell
                shelf={{
                    id,
                    title,
                    crumbs,
                    ...(layout === "timeline"
                        ? {
                              months: {
                                  source: timelineSource,
                                  activeMonth: timeline.activeMonth,
                                  onSelectMonth: timeline.selectMonth,
                                  monthHref: (next) => monthHref(next, undefined),
                              },
                          }
                        : {}),
                    entering: unfold === true,
                    ...(nodes === undefined ? {} : { nodes }),
                    panel: (
                        <ShelfConditionsPanel
                            conditions={conditions}
                            onChange={onConditionsChange}
                            type={type}
                            onTypeChange={onTypeChange}
                            unfold={unfold === true}
                            actions={actions}
                        />
                    ),
                }}
                onSearch={search.bar.show}
                actions={
                    <>
                        <EntryToolbar />
                        <UploadButton />
                        {layout === "timeline" && (
                            <Button
                                variant="ghost"
                                size="icon"
                                aria-label={t("pages.refreshNow")}
                                title={t("pages.refreshNow")}
                                onClick={() => void timeline.refresh()}
                            >
                                <RefreshCw />
                            </Button>
                        )}
                        {!narrow && <InfoPanelToggle open={infoPanel.open} onToggle={infoPanel.toggle} />}
                        <SettingsMenu
                            values={{
                                set: {
                                    view: layout,
                                    tileSize: display.tileSize,
                                    thumbnailShape: display.thumbnailShape,
                                },
                                sort,
                                onSet: onDisplayChange,
                                onSort: (patch) => onDisplayChange({ sort: { ...sort, ...patch } }),
                                // Only the Shelf's own value: without it, each archive opens by the folder settings at or above it, then the display preferences.
                                archiveOpen: value.display.archiveOpen,
                                onArchiveOpen: (archiveOpen) => onDisplayChange({ archiveOpen }),
                            }}
                        />
                    </>
                }
                panel={infoPanel.open ? <InfoPanel libraryId={CROSS_LIBRARY_SCOPE} selection={selection} /> : undefined}
                footer={
                    <StatusBar
                        totalCount={layout === "timeline" ? timeline.loadedCount : totalCount}
                        {...(layout === "timeline" ? { countLabel: t("pages.loadedCount") } : {})}
                        selectedCount={selection.items.size}
                        selectedBytes={selectedBytes}
                        progress={progress}
                    />
                }
            >
                <div className="flex h-full flex-col">
                    {search.bar.visible && (
                        <SearchBar
                            search={search.search}
                            onChange={search.bar.change}
                            onClose={search.bar.close}
                            place={layout === "timeline" ? "timelineShelf" : "normalShelf"}
                            offer={search.offer}
                            focusRequest={search.bar.focusRequest}
                            narrow={narrow}
                        />
                    )}
                    <div className="min-h-0 flex-1">
                        {layout === "timeline" ? (
                            <ShelfTimelineArea
                                key={timeline.rangeKey}
                                state={timeline}
                                source={timelineSource}
                                tileSize={display.tileSize}
                                shape={display.thumbnailShape}
                                narrow={narrow}
                                selection={selection}
                                onSelectionChange={setSelection}
                                onProgress={setProgress}
                                onOpen={open}
                            />
                        ) : layout === "list" ? (
                            <List
                                key={listingKey}
                                source={source}
                                place={place}
                                expectIndex={listing.scope.recursive === true}
                                shape={display.thumbnailShape}
                                narrow={narrow}
                                sort={sort}
                                onSort={(patch) => onDisplayChange({ sort: { ...sort, ...patch } })}
                                selection={selection}
                                onSelectionChange={setSelection}
                                onTotal={setTotalCount}
                                onProgress={setProgress}
                                onOpen={open}
                            />
                        ) : (
                            <Grid
                                key={listingKey}
                                source={source}
                                place={place}
                                expectIndex={listing.scope.recursive === true}
                                tileSize={display.tileSize}
                                shape={display.thumbnailShape}
                                narrow={narrow}
                                sort={sort}
                                selection={selection}
                                onSelectionChange={setSelection}
                                onTotal={setTotalCount}
                                onProgress={setProgress}
                                onOpen={open}
                            />
                        )}
                    </div>
                </div>
            </AppShell>
            <EntryNameDialog />
            <DeleteDialog
                target={narrow ? undefined : deletion}
                onClose={() => setDeletion(undefined)}
                onDeleted={() => setSelection(emptySelection)}
            />
            {view !== undefined && layout === "timeline" && (
                <TimelineViewer
                    source={timelineSource}
                    view={view}
                    originalImage={set.originalImage}
                    filmstripSize={set.filmstripSize}
                    onDisplaySetChange={updateSet}
                    narrow={narrow}
                    libraryReadonly={isReadonlyLibrary(entryAddress(CROSS_LIBRARY_SCOPE, viewKey(view)).libraryId)}
                    onChange={changeView}
                />
            )}
            {view !== undefined && layout !== "timeline" && (
                <Viewer
                    location={{ libraryId: CROSS_LIBRARY_SCOPE, path: "/", view }}
                    source={source}
                    sort={sort}
                    originalImage={set.originalImage}
                    filmstripSize={set.filmstripSize}
                    onDisplaySetChange={updateSet}
                    narrow={narrow}
                    libraryReadonly={isReadonlyLibrary(entryAddress(CROSS_LIBRARY_SCOPE, viewKey(view)).libraryId)}
                    onChange={changeView}
                />
            )}
        </EntryActionContext.Provider>
    );
}

/// How long the month being viewed waits before it is written into the URL, so that scrolling does not replace the URL on every row.
const MONTH_WRITE_DELAY_MS = 300;
/// While aggregation runs, how often its state and the months held in advance are read again.
const STATUS_POLL_MS = 2_000;
const MONTHS_POLL_MS = 10_000;

interface ShelfTimelineState {
    /// Where reading locations: the month chosen or opened, or the newest Entry.
    anchor: TimelineAnchor;
    /// Changes whenever reading starts again, so that the range and the selection are made anew.
    rangeKey: string;
    activeMonth: string | undefined;
    setVisibleMonth: (month: string | undefined) => void;
    selectMonth: (month: string) => void;
    running: boolean;
    processedFiles: number;
    loadedCount: number | undefined;
    setLoadedCount: (count: number) => void;
    refresh: () => Promise<void>;
}

/// The state of a Shelf in the timeline Layout that outlives its range: the month in the URL, the aggregation, and refreshing.
/// Reading starts again only when a month is chosen or opened; writing the month being viewed into the URL does not.
function useShelfTimeline({
    enabled,
    source,
    month,
    view,
    monthHref,
}: {
    enabled: boolean;
    source: TimelineSource;
    month: string | undefined;
    view: string | undefined;
    monthHref: (month: string | undefined, view: string | undefined) => string;
}): ShelfTimelineState {
    const navigate = useNavigate();
    const client = useQueryClient();
    const libraryIds = useMemo(() => locationLibraries(source), [source]);
    // The screen makes `monthHref` anew on each render, so the effect below reads the latest one through a ref.
    const hrefRef = useRef(monthHref);
    hrefRef.current = monthHref;
    // The month the screen last wrote into the URL while scrolling. Any other change of `month`, such as choosing a month or going back, rereads from that month.
    const written = useRef<string>(undefined);
    const [seenMonth, setSeenMonth] = useState(month);
    const [anchorMonth, setAnchorMonth] = useState(month);
    // Increased on every choice of a month, so that choosing the same month again rereads from its start.
    const [jump, setJump] = useState(0);
    if (month !== seenMonth) {
        setSeenMonth(month);
        if (month !== written.current) setAnchorMonth(month);
    }
    // A write is matched only by the change of `month` it causes.
    useEffect(() => {
        written.current = undefined;
    }, [month]);
    const anchor: TimelineAnchor =
        anchorMonth === undefined ? { kind: "newest" } : { kind: "month", month: anchorMonth, nonce: jump };
    const rangeKey = `${JSON.stringify([source.scope, source.filter])}:${anchorMonth ?? "newest"}:${jump}`;
    const [visibleMonth, setVisibleMonth] = useState<string>();
    const [loadedCount, setLoadedCount] = useState<number>();
    const [seenRange, setSeenRange] = useState(rangeKey);
    if (rangeKey !== seenRange) {
        setSeenRange(rangeKey);
        // The month seen in the old range is not written into the URL of the new one.
        setVisibleMonth(undefined);
        setLoadedCount(undefined);
    }

    const status = useQuery({
        ...timelineStatusQuery(libraryIds),
        enabled,
        refetchInterval: (query) => (query.state.data?.some((library) => library.running) ? STATUS_POLL_MS : false),
    });
    const running = enabled && (status.data?.some((library) => library.running) ?? false);
    const processedFiles = status.data?.reduce((sum, library) => sum + library.processedFiles, 0) ?? 0;
    useQuery({ ...timelineMonthsQuery(source), enabled, refetchInterval: running ? MONTHS_POLL_MS : false });
    // When aggregation ends, the months are read once more.
    const wasRunning = useRef(running);
    useEffect(() => {
        if (wasRunning.current && !running)
            void client.invalidateQueries({ queryKey: timelineMonthsQuery(source).queryKey });
        wasRunning.current = running;
    }, [running, client, source]);

    // The month being viewed goes into the URL without pushing onto history.
    useEffect(() => {
        if (!enabled || visibleMonth === undefined || visibleMonth === month) return;
        const timer = setTimeout(() => {
            written.current = visibleMonth;
            void navigate({ href: hrefRef.current(visibleMonth, view), replace: true });
        }, MONTH_WRITE_DELAY_MS);
        return () => clearTimeout(timer);
    }, [enabled, visibleMonth, month, view, navigate]);

    return {
        anchor,
        rangeKey,
        activeMonth: visibleMonth ?? month,
        setVisibleMonth,
        selectMonth: (next) => {
            setAnchorMonth(next);
            setJump((count) => count + 1);
            void navigate({ href: monthHref(next, undefined) });
        },
        running,
        processedFiles,
        loadedCount,
        setLoadedCount,
        refresh: async () => {
            try {
                await startTimelineScan(libraryIds);
                await refreshTimeline(client, libraryIds);
            } catch {
                toastError(t("pages.refreshFailed"));
            }
        },
    };
}

/// The range of a Shelf in the timeline Layout, read by cursor from its anchor, with the notice while aggregation runs.
function ShelfTimelineArea({
    state,
    source,
    tileSize,
    shape,
    narrow,
    selection,
    onSelectionChange,
    onProgress,
    onOpen,
}: {
    state: ShelfTimelineState;
    source: TimelineSource;
    tileSize: number;
    shape: "crop" | "fit";
    narrow: boolean;
    selection: Selection;
    onSelectionChange: (selection: Selection) => void;
    onProgress: (progress: SelectionProgress | undefined) => void;
    onOpen: (entry: Entry) => void;
}) {
    const store = useTimelineStore(source, state.anchor);
    const loaded = store.loadedItems.length;
    const { setLoadedCount } = state;
    useEffect(() => setLoadedCount(loaded), [loaded, setLoadedCount]);
    return (
        <div className="flex h-full flex-col">
            {state.running && (
                <p role="status" className="shrink-0 border-b p-2 text-sm text-muted-foreground">
                    {t("pages.aggregating", { count: state.processedFiles })}
                </p>
            )}
            <div className="min-h-0 flex-1">
                <TimelineGrid
                    store={store}
                    libraryId={CROSS_LIBRARY_SCOPE}
                    tileSize={tileSize}
                    shape={shape}
                    narrow={narrow}
                    selection={selection}
                    onSelectionChange={onSelectionChange}
                    onProgress={onProgress}
                    onVisibleMonth={state.setVisibleMonth}
                    onOpen={onOpen}
                    emptyMessage={state.running ? t("pages.aggregatingEmpty") : t("pages.empty")}
                />
            </div>
        </div>
    );
}
