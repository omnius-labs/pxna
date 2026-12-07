import { t } from "i18next";
import {
    Fragment,
    type KeyboardEvent,
    type MouseEvent,
    type ReactNode,
    useEffect,
    useState,
    useSyncExternalStore,
} from "react";
import type { ImageWants } from "../images/wants";
import { useImageWants } from "../images/wants";
import { useEntryActions } from "../library/actionContext";
import { isCut, useClipboard } from "../library/clipboard";
import { useDragScroll } from "../library/dnd";
import { ENTRY_KIND_LABELS, type Entry, entryKind, isFolderLike, isThumbnailable } from "../library/entries";
import { formatBytes, formatModifiedAt } from "../library/format";
import {
    LIST_COLUMN_MENU_STEP,
    LIST_COLUMN_WIDTHS,
    type ListColumn,
    listGridColumns,
    nextColumnWidth,
    useColumnWidths,
} from "../library/listColumns";
import { type ListingSource, sourceScope, useListing } from "../library/listing";
import type { DisplaySet, SortPreference } from "../library/preferences";
import { type Selection, selectionItem, selectionValue } from "../library/selection";
import { SORT_KEYS, SORT_LABELS, sortFromHeader } from "../library/sort";
import { type SelectionProgress, useEntryInteraction } from "../library/useEntryInteraction";
import { useListingRows } from "../library/useListingRows";
import { useRevealEntry } from "../library/useRevealEntry";
import { type ScrollDirection, tilePriority, wantedPagesForRows, wantedRows } from "../thumbnails/range";
import { EntryIcon } from "./EntryIcon";
import { EntryMenu } from "./EntryMenu";
import { ListingNotices } from "./ListingNotices";
import { LoadFailure } from "./LoadFailure";
import { ResizeHandle } from "./ResizeHandle";
import { SelectionCheck } from "./SelectionCheck";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger } from "./ui/context-menu";

const ROW_HEIGHT = 56;
const THUMBNAIL_SIDE = 40;
interface ListProps {
    /// 一覧の出どころ。フォルダの直下か、検索である。
    source: ListingSource;
    /// 検索の結果に出す場所。省略すると場所を出さない。
    place?: (entry: Entry) => string;
    /// 名前の索引が答える検索か。索引が答えなかったときに、索引を作成中という通知を出す。
    expectIndex?: boolean;
    libraryReadonly?: boolean;
    shape: DisplaySet["thumbnailShape"];
    narrow: boolean;
    sort: SortPreference;
    onSort: (sort: SortPreference) => void;
    /// The folder whose settings set the sort while they cannot be changed here. The headers then name it and do not sort.
    sortSetBy?: string;
    selection: Selection;
    onSelectionChange: (selection: Selection) => void;
    onTotal: (total: number | undefined) => void;
    onProgress: (progress: SelectionProgress | undefined) => void;
    onOpen: (entry: Entry) => void;
    /// 開いたときに選んで見せる、直下の Entry の名前。
    reveal?: string;
    onRevealed?: () => void;
}

/// 行の高さを固定し、未読のページでもスクロールバーが一覧全体を表すようにする。
export function List({
    source,
    place,
    expectIndex = false,
    libraryReadonly = false,
    shape,
    narrow,
    sort,
    onSort,
    sortSetBy,
    selection,
    onSelectionChange,
    onTotal,
    onProgress,
    onOpen,
    reveal,
    onRevealed,
}: ListProps) {
    const searching = source.kind === "shelf" || source.search !== undefined;
    const recursive = place !== undefined;
    const libraryId = sourceScope(source);
    const folderPath = source.kind === "folder" ? source.path : "/";
    const [wantedPages, setWantedPages] = useState<ReadonlySet<number>>(new Set());
    const listing = useListing(source, sort, wantedPages);
    const { totalCount, version } = listing;
    const [scrollElement, setScrollElement] = useState<HTMLDivElement | null>(null);
    useDragScroll(scrollElement);
    const { rowCount, virtualizer } = useListingRows(totalCount, 1, ROW_HEIGHT, scrollElement);
    const rows = virtualizer.getVirtualItems();
    useRevealEntry({
        listing,
        columns: 1,
        virtualizer,
        folderPath,
        name: reveal,
        onSelect: (entry, index) =>
            onSelectionChange({
                items: new Map([[entry.path, selectionValue(selectionItem(entry, libraryReadonly))]]),
                anchor: index,
            }),
        onDone: () => onRevealed?.(),
    });
    const { wants } = useImageWants(libraryId, 1, false, shape, THUMBNAIL_SIDE);
    const columnWidths = useColumnWidths();
    const columns = listGridColumns(columnWidths.widths, recursive);
    const [headerRow, setHeaderRow] = useState<HTMLDivElement | null>(null);
    // The widths the headings have now, which are less than the saved ones while the name and the location shrink to fit the listing.
    const [shown, setShown] = useState<Partial<Record<ListColumn, number>>>({});
    useEffect(() => {
        if (headerRow === null) return;
        const cells = [...headerRow.querySelectorAll<HTMLElement>("[data-column]")];
        const measure = () => {
            const next: Partial<Record<ListColumn, number>> = {};
            for (const cell of cells) {
                const width = Math.round(cell.getBoundingClientRect().width);
                // A heading that is not laid out is left to its saved width.
                if (width > 0) next[cell.dataset.column as ListColumn] = width;
            }
            setShown((current) => (JSON.stringify(current) === JSON.stringify(next) ? current : next));
        };
        const observer = new ResizeObserver(measure);
        for (const cell of cells) observer.observe(cell);
        measure();
        return () => observer.disconnect();
    }, [headerRow, recursive]);
    /// A column's heading. The handle on its right edge changes the column's width by dragging, by the left and right keys, and back to the initial width by a double click,
    /// and the heading's context menu does the same with a single pointer, without dragging.
    /// Both start from the width the column shows and tell it to assistive technology, even while the column has shrunk below its saved width or its usual minimum.
    const columnHeading = (
        column: ListColumn,
        label: string,
        content: ReactNode,
        sorted?: "ascending" | "descending" | "none",
    ) => {
        const saved = columnWidths.widths[column];
        const width = shown[column] ?? saved;
        const range = LIST_COLUMN_WIDTHS[column];
        const next = (asked: number) => nextColumnWidth(column, asked, width, saved);
        return (
            <ContextMenu>
                <ContextMenuTrigger asChild>
                    {/* biome-ignore lint/a11y/useFocusableInteractive: CSS グリッドによる疑似テーブルのヘッダセル。ネイティブ table への置換は別課題 */}
                    {/* biome-ignore lint/a11y/useSemanticElements: CSS グリッドによる疑似テーブルのヘッダセル。ネイティブ table への置換は別課題 */}
                    <div data-column={column} role="columnheader" className="relative flex min-w-0" aria-sort={sorted}>
                        {content}
                        <ResizeHandle
                            label={t("list.columnWidth", { column: label })}
                            range={{ ...range, min: Math.min(range.min, width) }}
                            width={width}
                            grows="right"
                            onResize={(asked) => columnWidths.resize(column, next(asked))}
                            onCommit={(asked) => columnWidths.commit(column, next(asked))}
                            onReset={() => columnWidths.reset(column)}
                            // The handle sits in the middle of the gap after the column, a little wider than it looks so that it is easy to grab.
                            className="absolute top-1 bottom-1 -right-[6px] z-10 w-1 bg-border after:absolute after:-inset-x-1 after:inset-y-0 hover:bg-ring"
                        />
                    </div>
                </ContextMenuTrigger>
                <ContextMenuContent aria-label={t("list.columnMenu", { column: label })}>
                    {/* A column that shows less than its saved width has no room to grow. */}
                    <ContextMenuItem
                        disabled={width < saved || width >= range.max}
                        onSelect={() => columnWidths.commit(column, next(width + LIST_COLUMN_MENU_STEP))}
                    >
                        {t("list.widen")}
                    </ContextMenuItem>
                    <ContextMenuItem
                        disabled={width <= range.min}
                        onSelect={() => columnWidths.commit(column, next(width - LIST_COLUMN_MENU_STEP))}
                    >
                        {t("list.narrow")}
                    </ContextMenuItem>
                    <ContextMenuItem onSelect={() => columnWidths.reset(column)}>
                        {t("list.resetWidth")}
                    </ContextMenuItem>
                </ContextMenuContent>
            </ContextMenu>
        );
    };
    const [direction, setDirection] = useState<ScrollDirection>("forward");
    if (virtualizer.scrollDirection !== null && virtualizer.scrollDirection !== direction)
        setDirection(virtualizer.scrollDirection);
    const firstRow = virtualizer.range?.startIndex;
    const lastRow = virtualizer.range?.endIndex;
    const desiredRange =
        firstRow === undefined || lastRow === undefined
            ? undefined
            : wantedRows({ firstRow, lastRow: lastRow, rowCount, direction });
    const desiredPages = desiredRange
        ? wantedPagesForRows(desiredRange.first, desiredRange.last, 1, totalCount ?? 0)
        : new Set<number>();
    if ([...wantedPages].join(",") !== [...desiredPages].join(",")) setWantedPages(desiredPages);
    // biome-ignore lint/correctness/useExhaustiveDependencies: totalCount と version は listing の更新を反映して再計算させる gate で、本体からは参照しない意図的な依存
    useEffect(() => {
        if (firstRow === undefined || lastRow === undefined) return;
        const { first, last, center } = wantedRows({ firstRow, lastRow, rowCount, direction });
        const wanted = new Map<string, number>();
        const delayed = new Set<string>();
        const prefetch = new Set<string>();
        for (let index = first; index <= last; index += 1) {
            const entry = listing.entryAt(index);
            if (entry && isThumbnailable(entry)) {
                if (isFolderLike(entry)) {
                    if (index < firstRow || index > lastRow) continue;
                    delayed.add(entry.path);
                }
                wanted.set(entry.path, tilePriority(index, 0, center));
                // 画面に出ていない行は先読みで、出ている行より後にする。
                if (index < firstRow || index > lastRow) prefetch.add(entry.path);
            }
        }
        wants.setWanted(wanted, delayed, prefetch);
    }, [firstRow, lastRow, rowCount, direction, totalCount, version, listing, wants]);
    useEffect(() => {
        onTotal(totalCount);
    }, [totalCount, onTotal]);
    const focus = (index: number) => {
        virtualizer.scrollToIndex(index);
        requestAnimationFrame(() => scrollElement?.querySelector<HTMLElement>(`[data-index="${index}"]`)?.focus());
    };
    const interaction = useEntryInteraction({
        listing,
        libraryReadonly,
        columns: 1,
        selection,
        onSelectionChange,
        onProgress,
        onFocus: focus,
        onOpen,
        openOnClick: narrow,
    });
    const loadedIndexes = rows.map((row) => row.index).filter((index) => listing.entryAt(index));
    const tabbable = loadedIndexes.includes(interaction.focusedIndex) ? interaction.focusedIndex : loadedIndexes[0];
    if (totalCount === undefined && listing.pageStatus(0) === "error")
        return (
            <LoadFailure
                error={listing.pageError(0)}
                label={t("common.contentsNotFound")}
                onRetry={() => listing.retry(0)}
            />
        );
    if (totalCount === undefined)
        return <p className="p-4 text-muted-foreground">{recursive ? t("common.searching") : t("common.loading")}</p>;
    return (
        <EntryMenu>
            <div className="flex h-full flex-col" data-view="list">
                <ListingNotices
                    truncated={listing.truncated}
                    indexing={expectIndex && listing.indexed === false}
                    missing={listing.missingLocations}
                />
                {!narrow && (
                    // biome-ignore lint/a11y/useFocusableInteractive: CSS グリッドによる疑似テーブルのヘッダ行。ネイティブ table への置換は別課題
                    // biome-ignore lint/a11y/useSemanticElements: CSS グリッドによる疑似テーブルのヘッダ行。ネイティブ table への置換は別課題
                    <div
                        className="grid shrink-0 items-center gap-2 border-b px-3 py-2 text-xs text-muted-foreground"
                        ref={setHeaderRow}
                        style={{ gridTemplateColumns: columns }}
                        role="row"
                        aria-label={t("list.columns")}
                    >
                        {/* biome-ignore lint/a11y/useFocusableInteractive: CSS グリッドによる疑似テーブルのヘッダセル。ネイティブ table への置換は別課題 */}
                        {/* biome-ignore lint/a11y/useSemanticElements: CSS グリッドによる疑似テーブルのヘッダセル。ネイティブ table への置換は別課題 */}
                        <span role="columnheader" aria-label={t("list.thumbnail")} />
                        {SORT_KEYS.map((key) => (
                            <Fragment key={key}>
                                {columnHeading(
                                    key,
                                    SORT_LABELS[key],
                                    <button
                                        type="button"
                                        className="min-w-0 truncate text-left enabled:hover:text-foreground"
                                        disabled={sortSetBy !== undefined}
                                        title={
                                            sortSetBy !== undefined
                                                ? t("settings.fromFolder", { folder: sortSetBy })
                                                : undefined
                                        }
                                        onClick={() => onSort(sortFromHeader(sort, key))}
                                    >
                                        {SORT_LABELS[key]}
                                        {sort.key === key ? (sort.order === "asc" ? " ↑" : " ↓") : ""}
                                    </button>,
                                    sort.key === key ? (sort.order === "asc" ? "ascending" : "descending") : "none",
                                )}
                                {recursive &&
                                    key === "name" &&
                                    columnHeading(
                                        "place",
                                        t("list.place"),
                                        <span className="truncate">{t("list.place")}</span>,
                                    )}
                            </Fragment>
                        ))}
                    </div>
                )}
                {totalCount === 0 ? (
                    <p className="p-4 text-muted-foreground">
                        {searching ? t("common.nothingMatches") : t("common.folderEmpty")}
                    </p>
                ) : (
                    <div
                        ref={setScrollElement}
                        role="listbox"
                        aria-label={folderPath}
                        aria-multiselectable="true"
                        className="min-h-0 flex-1 overflow-auto"
                    >
                        <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
                            {rows.map((row) => {
                                const entry = listing.entryAt(row.index);
                                return (
                                    <div
                                        key={row.key}
                                        className="absolute left-0 right-0"
                                        style={{ top: row.start, height: row.size }}
                                    >
                                        {entry ? (
                                            <EntryMenu entry={entry} allowDrop={false}>
                                                <ListRow
                                                    entry={entry}
                                                    place={place?.(entry)}
                                                    columns={columns}
                                                    index={row.index}
                                                    narrow={narrow}
                                                    shape={shape}
                                                    wants={wants}
                                                    selected={selection.items.has(entry.path)}
                                                    focusable={row.index === tabbable}
                                                    onClick={interaction.click}
                                                    onKeyDown={interaction.keyDown}
                                                    onOpen={() => interaction.open(entry)}
                                                />
                                            </EntryMenu>
                                        ) : (
                                            <div data-placeholder="" className="h-full border-b bg-muted/40" />
                                        )}
                                    </div>
                                );
                            })}
                        </div>
                    </div>
                )}
                {[...wantedPages]
                    .filter((page) => listing.pageStatus(page) === "error")
                    .map((page) => (
                        <LoadFailure
                            key={page}
                            error={listing.pageError(page)}
                            label={t("common.rangeNotFound")}
                            onRetry={() => listing.retry(page)}
                            compact
                        />
                    ))}
            </div>
        </EntryMenu>
    );
}

interface RowProps {
    entry: Entry;
    place?: string;
    /// The grid template shared with the header, so that the cells line up under their headings.
    columns: string;
    index: number;
    narrow: boolean;
    shape: DisplaySet["thumbnailShape"];
    wants: ImageWants;
    selected: boolean;
    focusable: boolean;
    onClick: (event: MouseEvent, index: number) => void;
    onKeyDown: (event: KeyboardEvent, index: number) => void;
    onOpen: () => void;
}
function ListRow({
    entry,
    place,
    columns,
    index,
    narrow,
    shape,
    wants,
    selected,
    focusable,
    onClick,
    onKeyDown,
    onOpen,
}: RowProps) {
    const actions = useEntryActions();
    const clipboard = useClipboard();
    const cut = isCut(clipboard.contents, actions?.libraryId ?? "", entry.path);
    const thumbnail = useSyncExternalStore(wants.subscribe, () => wants.getState(entry.path));
    const kind = entryKind(entry);
    const modified = formatModifiedAt(entry.metadata?.modifiedAt);
    const size = formatBytes(entry.metadata?.size);
    return (
        <div
            role="option"
            data-index={index}
            data-kind={kind}
            aria-selected={selected}
            tabIndex={focusable ? 0 : -1}
            title={entry.name}
            className={`h-full items-center gap-2 border-b px-3 text-sm outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring ${narrow ? "flex" : "grid"} ${selected ? "bg-accent text-accent-foreground" : "hover:bg-muted/50"}`}
            style={{
                opacity: cut ? 0.4 : undefined,
                gridTemplateColumns: narrow ? undefined : columns,
            }}
            onClick={(event) => onClick(event, index)}
            onKeyDown={(event) => onKeyDown(event, index)}
            onDoubleClick={onOpen}
        >
            <div className="relative shrink-0">
                <div
                    className="flex items-center justify-center overflow-hidden rounded bg-muted text-muted-foreground"
                    style={{ width: THUMBNAIL_SIDE, height: THUMBNAIL_SIDE }}
                >
                    {thumbnail.status === "ready" ? (
                        <img
                            src={thumbnail.url}
                            alt=""
                            draggable={false}
                            className={`h-full w-full ${shape === "fit" ? "object-contain" : "object-cover"}`}
                        />
                    ) : (
                        <EntryIcon kind={kind} className="size-6" />
                    )}
                </div>
                {selected && <SelectionCheck className="-top-1 -left-1" />}
            </div>
            {narrow ? (
                <div className="min-w-0" data-two-lines="">
                    <div className="truncate">{entry.name}</div>
                    <div className="truncate text-xs text-muted-foreground">
                        {place !== undefined && `${place} · `}
                        {modified} · {size}
                    </div>
                </div>
            ) : (
                <>
                    <span className="truncate">{entry.name}</span>
                    {place !== undefined && (
                        <span title={place} className="truncate text-xs text-muted-foreground">
                            {place}
                        </span>
                    )}
                    <span className="text-xs text-muted-foreground">{modified}</span>
                    <span className="text-xs text-muted-foreground">{size}</span>
                    <span className="text-xs text-muted-foreground">{ENTRY_KIND_LABELS[kind]}</span>
                </>
            )}
            {/* Positioned out of the grid's flow, so it takes no column. */}
            {cut && <span className="sr-only">{t("common.cutState")}</span>}
        </div>
    );
}
