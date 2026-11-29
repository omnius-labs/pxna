import { type UseQueryResult, useQuery, useQueryClient } from "@tanstack/react-query";
import { useBlocker, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { t } from "i18next";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { toast } from "sonner";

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
import { ShelfNameDialog } from "../components/ShelfNameDialog";
import { StatusBar } from "../components/StatusBar";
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
import { Viewer } from "../components/Viewer";
import { EntryActionContext, type EntryEditing } from "../library/actionContext";
import { useClipboard } from "../library/clipboard";
import { type Entry, entryKind, entryPlace, isFolderLike } from "../library/entries";
import { useInfoPanel } from "../library/infoPanel";
import type { ListingSource } from "../library/listing";
import { type SortPreference, useNarrowScreen, usePreferences } from "../library/preferences";
import { librariesQuery } from "../library/queries";
import {
    rememberUnsavedShelf,
    subscribeUnsavedShelfDisplay,
    unsavedShelfDisplay,
    updateUnsavedShelfDisplay,
} from "../library/searchReturn";
import { emptySelection, type Selection, selectionBytes } from "../library/selection";
import {
    createShelf,
    hasFilterConditions,
    replaceShelf,
    resolveShelfDisplay,
    type ShelfValue,
    savedShelfValue,
    shelfInput,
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

/// A change from the settings menu or the list's sort headings: the values of the set in use, and the sort.
export interface DisplayPatch {
    view?: "grid" | "list";
    tileSize?: number;
    thumbnailShape?: "crop" | "fit";
    sort?: SortPreference;
}

/// An Unsaved Shelf at `/search`, whose conditions and Layout are in the query, and whose other display values are kept for the tab.
export function UnsavedShelfPage() {
    const query = useSearch({ from: "/authed/search" });
    const location = useMemo(() => unsavedShelfLocation(query), [query]);
    const navigate = useNavigate();
    const client = useQueryClient();
    const libraries = useQuery(librariesQuery);
    const libraryIds = useMemo(() => (libraries.data ?? []).map((library) => library.id), [libraries.data]);
    const tabDisplay = useSyncExternalStore(subscribeUnsavedShelfDisplay, unsavedShelfDisplay);
    const [naming, setNaming] = useState(false);

    // Remember the conditions for the entrances of search. The same conditions are not remembered again.
    const remembered = JSON.stringify({ ...location, view: undefined });
    // biome-ignore lint/correctness/useExhaustiveDependencies: 内容が同じ間は覚え直さない
    useEffect(() => rememberUnsavedShelf(location), [remembered]);

    if (libraries.data === undefined) return <LibrariesPending libraries={libraries} />;
    const base = unsavedShelfValue(location, libraryIds);
    const set = {
        ...(location.layout === undefined ? {} : { view: location.layout }),
        ...(tabDisplay.tileSize === undefined ? {} : { tileSize: tabDisplay.tileSize }),
        ...(tabDisplay.thumbnailShape === undefined ? {} : { thumbnailShape: tabDisplay.thumbnailShape }),
    };
    const value: ShelfValue = {
        ...base,
        display: { wide: set, narrow: set, ...(tabDisplay.sort === undefined ? {} : { sort: tabDisplay.sort }) },
    };
    return (
        <>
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
                onDisplayChange={({ view, ...rest }) => {
                    if (Object.keys(rest).length > 0) updateUnsavedShelfDisplay(rest);
                    if (view !== undefined)
                        void navigate({ href: unsavedShelfHref({ ...location, layout: view }), replace: true });
                }}
                actions={
                    <Button size="sm" variant="outline" onClick={() => setNaming(true)}>
                        {t("shelf.saveAs")}
                    </Button>
                }
                view={location.view}
                viewHref={(view) => unsavedShelfHref({ ...location, view })}
            />
            {naming && (
                <ShelfNameDialog
                    title={t("shelf.nameTitle")}
                    submitLabel={t("shelf.saveAs")}
                    onClose={() => setNaming(false)}
                    onSubmit={async (name) => {
                        try {
                            const shelf = await createShelf(client, shelfInput(name, value));
                            void navigate({ href: shelfHref(shelf.id) });
                        } catch (error) {
                            toast.error(t("shelf.createFailed"));
                            throw error;
                        }
                    }}
                />
            )}
        </>
    );
}

/// A saved Shelf at `/shelves/{id}`, whose conditions and display values are read from the daemon.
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
    return <SavedShelfScreen key={id} id={id} value={savedShelfValue(shelf)} name={shelf.name} view={search.view} />;
}

/// A change of a saved Shelf applies to the listing at once and is held as a draft of the whole value until it is saved or reverted.
/// Leaving the Shelf with a draft asks whether to discard it; moving the viewer within the Shelf does not.
function SavedShelfScreen({ id, value, name, view }: { id: string; value: ShelfValue; name: string; view?: string }) {
    const navigate = useNavigate();
    const client = useQueryClient();
    const libraries = useQuery(librariesQuery);
    const libraryIds = (libraries.data ?? []).map((library) => library.id);
    const narrow = useNarrowScreen();
    const [draft, setDraft] = useState<ShelfValue>();
    const [saving, setSaving] = useState(false);
    const current = draft ?? value;
    const changed = draft !== undefined && !sameShelfValue(draft, value);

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
            toast.error(t("shelf.saveFailed"));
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
                conditions={unsavedShelfLocationOf(current, undefined, undefined)}
                requested={true}
                onConditionsChange={(next) => {
                    setDraft({ ...unsavedShelfValue(next, libraryIds), display: current.display });
                    if (view !== undefined) void navigate({ href: shelfHref(id), replace: true });
                }}
                onDisplayChange={(patch) => setDraft(withDisplay(current, patch, narrow))}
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
                viewHref={(next) => shelfHref(id, next)}
            />
            <AlertDialog open={blocker.status === "blocked"}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{t("shelf.discardTitle")}</AlertDialogTitle>
                        <AlertDialogDescription>{t("shelf.discardDescription")}</AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel onClick={() => blocker.reset?.()}>{t("shelf.keep")}</AlertDialogCancel>
                        <AlertDialogAction onClick={() => blocker.proceed?.()}>{t("shelf.discard")}</AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}

/// Whether two Shelf values list the same and look the same, ignoring how absent values are written.
function sameShelfValue(a: ShelfValue, b: ShelfValue): boolean {
    const form = (value: ShelfValue) =>
        JSON.stringify([unsavedShelfLocationOf(value, undefined, undefined), compact(value.display)]);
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
    const { sort, ...setPatch } = patch;
    const key = narrow ? "narrow" : "wide";
    return {
        ...value,
        display: {
            ...value.display,
            ...(Object.keys(setPatch).length === 0 ? {} : { [key]: { ...value.display[key], ...setPatch } }),
            ...(sort === undefined ? {} : { sort }),
        },
    };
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
    /// A change from the settings menu or the list's sort headings, which goes into the Shelf instead of the display preferences.
    onDisplayChange: (patch: DisplayPatch) => void;
    /// The save controls at the end of the conditions bar.
    actions?: ReactNode;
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
    onDisplayChange,
    actions,
    view,
    viewHref,
}: ShelfScreenProps) {
    const navigate = useNavigate();
    const libraries = useQuery(librariesQuery);
    const { preferences, set, narrow, updateSet } = usePreferences();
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
                        <ShelfConditionsRow conditions={conditions} onChange={onConditionsChange} actions={actions} />
                    ) : undefined,
                }}
                actions={
                    <>
                        <EntryToolbar />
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
                            }}
                        />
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
                            actions={actions}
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
