import { type UseQueryResult, useQuery } from "@tanstack/react-query";
import { useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { t } from "i18next";
import { useCallback, useEffect, useMemo, useState } from "react";

import { AppShell } from "../components/AppShell";
import { DeleteDialog, type DeleteTarget } from "../components/DeleteDialog";
import { EntryToolbar } from "../components/EntryMenu";
import { Grid } from "../components/Grid";
import { InfoPanel, InfoPanelToggle } from "../components/InfoPanel";
import { List } from "../components/List";
import { LoadFailure } from "../components/LoadFailure";
import { EntryNameDialog } from "../components/NameDialog";
import { SettingsMenu } from "../components/SettingsMenu";
import { ShelfConditionsBar, ShelfConditionsRow } from "../components/ShelfConditionsBar";
import { StatusBar } from "../components/StatusBar";
import { Viewer } from "../components/Viewer";
import { EntryActionContext, type EntryEditing } from "../library/actionContext";
import { useClipboard } from "../library/clipboard";
import { type Entry, entryKind, entryPlace, isFolderLike } from "../library/entries";
import { useInfoPanel } from "../library/infoPanel";
import type { ListingSource } from "../library/listing";
import { usePreferences } from "../library/preferences";
import { librariesQuery } from "../library/queries";
import { rememberUnsavedShelf } from "../library/searchReturn";
import { emptySelection, type Selection, selectionBytes } from "../library/selection";
import {
    hasFilterConditions,
    resolveShelfDisplay,
    type ShelfValue,
    savedShelfValue,
    shelvesQuery,
    unsavedShelfLocationOf,
    unsavedShelfValue,
} from "../library/shelves";
import { clipboardCommand, isTypingTarget } from "../library/shortcuts";
import type { SelectionProgress } from "../library/useEntryInteraction";
import {
    browseHref,
    CROSS_LIBRARY_SCOPE,
    entryAddress,
    parentPath,
    relativePath,
    shelfHref,
    type UnsavedShelfLocation,
    unsavedShelfHref,
    unsavedShelfLocation,
    viewKey,
} from "../location";
import { fileContentUrl } from "../viewer/urls";

/// An Unsaved Shelf at `/search`, whose conditions are all in the query.
export function UnsavedShelfPage() {
    const query = useSearch({ from: "/authed/search" });
    const location = useMemo(() => unsavedShelfLocation(query), [query]);
    const navigate = useNavigate();
    const libraries = useQuery(librariesQuery);
    const libraryIds = useMemo(() => (libraries.data ?? []).map((library) => library.id), [libraries.data]);

    // Remember the conditions for the entrances of search. The same conditions are not remembered again.
    const remembered = JSON.stringify({ ...location, view: undefined });
    // biome-ignore lint/correctness/useExhaustiveDependencies: 内容が同じ間は覚え直さない
    useEffect(() => rememberUnsavedShelf(location), [remembered]);

    if (libraries.data === undefined) return <LibrariesPending libraries={libraries} />;
    const value = unsavedShelfValue(location, libraryIds);
    return (
        <ShelfScreen
            title={t("shelf.unsaved")}
            value={value}
            conditions={location}
            requested={hasFilterConditions(value.filter)}
            // Changing conditions replaces the URL and closes the viewer.
            onConditionsChange={(next) =>
                void navigate({
                    href: unsavedShelfHref({ ...next, layout: location.layout, view: undefined }),
                    replace: true,
                })
            }
            view={location.view}
            viewHref={(view) => unsavedShelfHref({ ...location, view })}
        />
    );
}

/// A saved Shelf at `/shelves/{id}`, whose conditions are read from the daemon.
export function SavedShelfPage() {
    const { id } = useParams({ from: "/authed/shelves/$id" });
    const search = useSearch({ from: "/authed/shelves/$id" });
    const shelves = useQuery(shelvesQuery);
    const libraries = useQuery(librariesQuery);
    if (libraries.data === undefined) return <LibrariesPending libraries={libraries} />;
    const shelf = shelves.data?.find((candidate) => candidate.id === id);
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
    // A changed condition applies to the listing at once and is kept only while the Shelf is open.
    return <SavedShelfScreen key={id} id={id} value={savedShelfValue(shelf)} name={shelf.name} view={search.view} />;
}

function SavedShelfScreen({ id, value, name, view }: { id: string; value: ShelfValue; name: string; view?: string }) {
    const navigate = useNavigate();
    const libraries = useQuery(librariesQuery);
    const libraryIds = (libraries.data ?? []).map((library) => library.id);
    const [draft, setDraft] = useState<UnsavedShelfLocation>();
    const conditions = draft ?? unsavedShelfLocationOf(value, undefined, undefined);
    const current = draft === undefined ? value : { ...unsavedShelfValue(draft, libraryIds), display: value.display };
    return (
        <ShelfScreen
            id={id}
            title={name}
            value={current}
            conditions={conditions}
            requested={true}
            onConditionsChange={(next) => {
                setDraft(next);
                if (view !== undefined) void navigate({ href: shelfHref(id), replace: true });
            }}
            view={view}
            viewHref={(next) => shelfHref(id, next)}
        />
    );
}

function LibrariesPending({ libraries }: { libraries: UseQueryResult<unknown> }) {
    return (
        <AppShell shelf={{ title: t("shelf.unsaved") }}>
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

interface ShelfScreenProps {
    /// The saved Shelf's id, highlighted in the left area. Absent for an Unsaved Shelf.
    id?: string;
    title: string;
    value: ShelfValue;
    /// The conditions the bar shows.
    conditions: UnsavedShelfLocation;
    /// Whether the listing is requested. An Unsaved Shelf whose only condition is its starts is not.
    requested: boolean;
    onConditionsChange: (next: UnsavedShelfLocation) => void;
    /// The Entry open in the viewer, as the Library id followed by the Library-relative path.
    view?: string;
    viewHref: (view: string | undefined) => string;
}

/// A Shelf's listing with the conditions bar above it. A Shelf spans Libraries, so its Entries are told apart by keys that include the Library.
function ShelfScreen({
    id,
    title,
    value,
    conditions,
    requested,
    onConditionsChange,
    view,
    viewHref,
}: ShelfScreenProps) {
    const navigate = useNavigate();
    const libraries = useQuery(librariesQuery);
    const { preferences, set, narrow, updateSort, updateSet } = usePreferences();
    const infoPanel = useInfoPanel();
    const clipboard = useClipboard();

    const libraryList = libraries.data ?? [];
    const readonlyLibraries = new Set(libraryList.filter((library) => library.readonly).map((library) => library.id));
    const isReadonlyLibrary = (libraryId: string) => !libraries.data || readonlyLibraries.has(libraryId);
    const display = resolveShelfDisplay(preferences, value.display, narrow);
    // The timeline Layout is not built yet, so a Shelf that asks for it is shown in the grid.
    const layout = display.layout === "list" ? "list" : "grid";
    const sort = display.sort;
    const source: ListingSource = { kind: "shelf", scope: value.scope, filter: value.filter };

    const [selection, setSelection] = useState<Selection>(emptySelection);
    const [editing, setEditing] = useState<EntryEditing>();
    const [deletion, setDeletion] = useState<DeleteTarget>();
    const [totalCount, setTotalCount] = useState<number>();
    const [progress, setProgress] = useState<SelectionProgress>();
    // A change of the conditions or the Layout drops the selection and what was read. Correct it while drawing, because correcting it in an effect redraws twice.
    const viewState = JSON.stringify([value.scope, value.filter, layout]);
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
            if (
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
    }, [narrow, canDelete, canRename, requestDelete, rename, selection.items.size, cut, copy]);

    const selectedFile = selection.items.size === 1 ? [...selection.items][0] : undefined;
    const downloadHref =
        selectedFile && !selectedFile[1].folder ? fileContentUrl(CROSS_LIBRARY_SCOPE, selectedFile[0]) : undefined;
    const selectedBytes = selectionBytes(selection);

    // A folder or an archive is opened in folder view. An image or a video opens in the viewer, pushing onto history; moving and closing in the viewer do not.
    const open = (entry: Entry) => {
        if (isFolderLike(entry)) {
            const { libraryId, path } = entryAddress(CROSS_LIBRARY_SCOPE, entry.path);
            void navigate({ href: browseHref({ libraryId, path }) });
        } else if (entryKind(entry) === "image" || entryKind(entry) === "video") {
            void navigate({ href: viewHref(relativePath("/", entry.path)) });
        }
    };
    const changeView = (name: string | undefined) => void navigate({ href: viewHref(name), replace: true });

    // The parent folder shown while a Shelf reads descendants or has starts in several Libraries: relative to the start when there is one start, or else the Library name followed by the Library-relative path.
    const starts = value.scope.starts;
    const place = (() => {
        const severalLibraries = new Set(starts.map((start) => start.libraryId)).size > 1;
        if (!value.scope.recursive && !severalLibraries) return undefined;
        const names = new Map(libraryList.map((library) => [library.id, library.name]));
        const only = starts.length === 1 ? starts[0] : undefined;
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
                libraryReadonly,
                narrow,
                canCreate: false,
                selection,
                setSelection,
                editing,
                create: () => {},
                cut,
                copy,
                rename,
                downloadHref,
                delete: requestDelete,
                finish,
                crossLibrary: true,
                reveal,
            }}
        >
            <AppShell
                shelf={{
                    id,
                    title,
                    field: narrow ? (
                        <ShelfConditionsRow conditions={conditions} onChange={onConditionsChange} />
                    ) : undefined,
                }}
                actions={
                    <>
                        <EntryToolbar />
                        {!narrow && <InfoPanelToggle open={infoPanel.open} onToggle={infoPanel.toggle} />}
                        <SettingsMenu />
                    </>
                }
                panel={infoPanel.open ? <InfoPanel libraryId={CROSS_LIBRARY_SCOPE} selection={selection} /> : undefined}
                footer={
                    <StatusBar
                        totalCount={totalCount}
                        selectedCount={selection.items.size}
                        selectedBytes={selectedBytes}
                        progress={progress}
                    />
                }
            >
                <div className="flex h-full flex-col">
                    {!narrow && (
                        <ShelfConditionsBar
                            conditions={conditions}
                            onChange={onConditionsChange}
                            defaultOpen={!requested}
                        />
                    )}
                    <div className="min-h-0 flex-1">
                        {!requested ? (
                            <p className="p-4 text-muted-foreground">{t("shelf.notEntered")}</p>
                        ) : layout === "list" ? (
                            <List
                                key={listingKey}
                                source={source}
                                place={place}
                                expectIndex={value.scope.recursive === true}
                                shape={display.thumbnailShape}
                                narrow={narrow}
                                sort={sort}
                                onSort={updateSort}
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
                                expectIndex={value.scope.recursive === true}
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
            {view !== undefined && requested && (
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
