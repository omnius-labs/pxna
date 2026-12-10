import { useQuery } from "@tanstack/react-query";
import { t } from "i18next";
import {
    ArrowDownWideNarrow,
    ArrowUpNarrowWide,
    BookOpen,
    Crop,
    Expand,
    Folder,
    Image as ImageIcon,
    LayoutGrid,
    List as ListIcon,
    Settings,
} from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { versionQuery } from "../api/version";
import { type LanguagePreference, readLanguagePreference, setLanguagePreference } from "../i18n";
import type { ArchiveOpen, FolderDisplayState, FolderValueName } from "../library/folderSettings";
import { MAX_TILE_SIZE, MIN_TILE_SIZE } from "../library/grid";
import { type DisplaySet, type SortPreference, usePreferences } from "../library/preferences";
import { directionFromKey, directionFromWheel, isTypingTarget, stepTileSize } from "../library/shortcuts";
import { ORDER_LABELS, SORT_KEYS, SORT_LABELS } from "../library/sort";
import type { ShelfLayout as DisplayLayout } from "../location";
import { Button } from "./ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";
import { Slider } from "./ui/slider";
import { Switch } from "./ui/switch";
import { ToggleGroup, ToggleGroupItem } from "./ui/toggle-group";

/// ホイールで続けて動かしたときに、段階が一気に端まで動かないよう、1 回の増減の間に空ける時間。
const WHEEL_STEP_INTERVAL_MS = 150;

/// The values the menu shows and where its changes go, when a screen keeps them elsewhere than in the display preferences, as a Shelf does.
export interface SettingsMenuValues {
    set: Pick<DisplaySet, "tileSize" | "thumbnailShape"> & { view: DisplayLayout };
    sort: SortPreference;
    onSet: (patch: {
        view?: "grid" | "list";
        tileSize?: number;
        thumbnailShape?: DisplaySet["thumbnailShape"];
    }) => void;
    onSort: (patch: Partial<SortPreference>) => void;
    /// How an archive opens, as the screen holds it. A Shelf that leaves it to the folders and the display preferences has none, and no choice is selected.
    archiveOpen: ArchiveOpen | undefined;
    onArchiveOpen: (archiveOpen: ArchiveOpen) => void;
    /// The folder settings of folder view. Absent in a Shelf.
    folder?: FolderMenu;
}

/// What the menu shows about the folder settings of the current folder.
export interface FolderMenu {
    /// Whether the folder settings were read. Until then the switch and the reset are not offered.
    available: boolean;
    /// The switch "このフォルダ以下に保存".
    saveForFolder: boolean;
    onSaveForFolder: (on: boolean) => void;
    /// Removes the current folder's settings. Absent when it has none.
    onReset?: () => void;
    /// The folder each value comes from, named for the menu, when a folder sets it.
    sources: Partial<Record<FolderValueName, string>>;
    /// The values that cannot be changed now.
    locked: Partial<Record<FolderValueName, boolean>>;
}

/// The menu's values in folder view: the current folder's resolved values, its changes sent where the switch says, and the folders values come from named by `label`.
export function folderViewMenuValues(display: FolderDisplayState, label: (path: string) => string): SettingsMenuValues {
    return {
        set: {
            view: display.values.view,
            tileSize: display.values.tileSize,
            thumbnailShape: display.values.thumbnailShape,
        },
        sort: display.values.sort,
        onSet: ({ view, ...rest }) => display.change(view === "grid" || view === "list" ? { ...rest, view } : rest),
        onSort: (patch) => display.change({ sort: patch }),
        archiveOpen: display.values.archiveOpen,
        onArchiveOpen: (archiveOpen) => display.change({ archiveOpen }),
        folder: {
            available: !display.unread,
            saveForFolder: display.saveForFolder,
            onSaveForFolder: display.setSaveForFolder,
            onReset: display.own ? () => void display.reset() : undefined,
            sources: Object.fromEntries(
                Object.entries(display.sources).flatMap(([name, path]) =>
                    path === undefined ? [] : [[name, label(path)]],
                ),
            ),
            locked: display.locked,
        },
    };
}

/// 表示設定のポップオーバーを開く歯車のボタン。今使っている組の値と並べ替えを直接変える。
/// 広い画面でも狭い画面でも同じポップオーバーを使い、もう一方の組はその幅の画面から変える。
/// Without `values`, the menu shows and changes the display preferences.
export function SettingsMenu({ values }: { values?: SettingsMenuValues }) {
    const preferences = usePreferences();
    const narrow = preferences.narrow;
    const set = values?.set ?? preferences.set;
    const sort = values?.sort ?? preferences.sort;
    // The display preferences hold the grid and the list only.
    const updateSet: SettingsMenuValues["onSet"] =
        values?.onSet ??
        (({ view, ...rest }) => preferences.updateSet(view === "grid" || view === "list" ? { ...rest, view } : rest));
    const updateSort = values?.onSort ?? preferences.updateSort;
    const archiveOpen = values !== undefined ? values.archiveOpen : (preferences.preferences.archiveOpen ?? "folder");
    const updateArchiveOpen = values?.onArchiveOpen ?? preferences.updateArchiveOpen;
    const folder = values?.folder;
    // The daemon tells every session of a newer release once; a failure leaves the notice off, since Pxna works without it.
    const version = useQuery(versionQuery).data;
    const updateAvailable = version?.latest !== undefined;
    // A tile size that a folder sets cannot be changed while the switch is off, from the shortcuts as from the menu.
    useTileSizeShortcuts(!narrow && set.view !== "list" && !folder?.locked.tileSize, set.tileSize, (tileSize) =>
        updateSet({ tileSize }),
    );

    return (
        <Popover>
            <PopoverTrigger asChild>
                <Button
                    variant="ghost"
                    size="icon"
                    aria-label={t("common.settings")}
                    title={t("common.settings")}
                    className="relative"
                >
                    <Settings />
                    {updateAvailable && (
                        <span
                            data-update-mark
                            className="bg-primary absolute top-1.5 right-1.5 size-1.5 rounded-full"
                        />
                    )}
                </Button>
            </PopoverTrigger>
            <PopoverContent align="end" className="w-80">
                <UpdateNotice />
                {folder?.available && <FolderSwitch folder={folder} />}
                <DisplaySettings
                    set={set}
                    sort={sort}
                    onSet={updateSet}
                    onSort={updateSort}
                    archiveOpen={archiveOpen}
                    onArchiveOpen={updateArchiveOpen}
                    folder={folder}
                />
            </PopoverContent>
        </Popover>
    );
}

/// The newer release the daemon found, with the step that applies the update on this distribution (design.md §9.5).
function UpdateNotice() {
    const version = useQuery(versionQuery).data;
    const latest = version?.latest;
    if (version === undefined || latest === undefined) return null;

    return (
        <div className="mb-4 space-y-1 border-b pb-3">
            <p className="text-sm font-medium">{t("update.available", { version: latest.version })}</p>
            <p className="text-muted-foreground text-sm">{t(`update.step.${version.distribution}`)}</p>
            <a className="text-sm underline underline-offset-4" href={latest.url} target="_blank" rel="noreferrer">
                {t("update.open")}
            </a>
        </div>
    );
}

/// The switch "このフォルダ以下に保存" and "リセット", above the values they decide the destination of.
function FolderSwitch({ folder }: { folder: FolderMenu }) {
    return (
        <div className="mb-4 flex items-center gap-2 border-b pb-3">
            <Switch
                id="settings-save-for-folder"
                checked={folder.saveForFolder}
                onCheckedChange={folder.onSaveForFolder}
            />
            <label htmlFor="settings-save-for-folder" className="min-w-0 flex-1 text-sm">
                {t("settings.saveForFolder")}
            </label>
            {folder.onReset !== undefined && (
                <Button variant="outline" size="sm" onClick={folder.onReset}>
                    {t("settings.reset")}
                </Button>
            )}
        </div>
    );
}

interface DisplaySettingsProps {
    set: SettingsMenuValues["set"];
    sort: SortPreference;
    onSet: SettingsMenuValues["onSet"];
    onSort: (patch: Partial<SortPreference>) => void;
    archiveOpen: ArchiveOpen | undefined;
    onArchiveOpen: (archiveOpen: ArchiveOpen) => void;
    folder: FolderMenu | undefined;
}

/// 効いている値の選択だけを出す。ビューアだけの設定（フィルムストリップの大きさと元の画像への差し替え）はビューアの設定にある。
/// A value that a folder sets is in effect, so it is shown with that folder named, and while it cannot be changed it is disabled.
function DisplaySettings({ set, sort, onSet, onSort, archiveOpen, onArchiveOpen, folder }: DisplaySettingsProps) {
    const source = (name: FolderValueName) => folder?.sources[name];
    const locked = (name: FolderValueName) => folder?.locked[name] ?? false;
    return (
        <div className="flex flex-col gap-4">
            {/* The timeline Layout is a Shelf type's, so the menu offers the grid and the list only, and a timeline Shelf has no Layout choice. */}
            {set.view !== "timeline" && (
                <Field label={t("settings.listView")} source={source("view")}>
                    <ToggleGroup
                        type="single"
                        variant="outline"
                        size="sm"
                        value={set.view}
                        disabled={locked("view")}
                        aria-label={t("settings.listView")}
                        onValueChange={(value) => (value === "grid" || value === "list") && onSet({ view: value })}
                    >
                        <ToggleGroupItem value="grid">
                            <LayoutGrid />
                            {t("settings.grid")}
                        </ToggleGroupItem>
                        <ToggleGroupItem value="list">
                            <ListIcon />
                            {t("settings.list")}
                        </ToggleGroupItem>
                    </ToggleGroup>
                </Field>
            )}
            {set.view !== "list" && (
                <Field label={t("settings.tileSize")} source={source("tileSize")}>
                    <div className="flex items-center gap-2">
                        <ImageIcon className="size-3 shrink-0 text-muted-foreground" />
                        <Slider
                            value={[set.tileSize]}
                            min={MIN_TILE_SIZE}
                            max={MAX_TILE_SIZE}
                            step={1}
                            disabled={locked("tileSize")}
                            aria-label={t("settings.tileSize")}
                            onValueChange={([tileSize]) => tileSize !== undefined && onSet({ tileSize })}
                        />
                        <ImageIcon className="size-4 shrink-0 text-muted-foreground" />
                    </div>
                </Field>
            )}
            <Field label={t("settings.thumbnailShape")} source={source("thumbnailShape")}>
                <ToggleGroup
                    type="single"
                    variant="outline"
                    size="sm"
                    value={set.thumbnailShape}
                    disabled={locked("thumbnailShape")}
                    aria-label={t("settings.thumbnailShape")}
                    // 選んでいる項目をもう一度押すと値が空になるので、無視する。
                    onValueChange={(value) => (value === "crop" || value === "fit") && onSet({ thumbnailShape: value })}
                >
                    <ToggleGroupItem value="crop">
                        <Crop />
                        {t("settings.crop")}
                    </ToggleGroupItem>
                    <ToggleGroupItem value="fit">
                        <Expand />
                        {t("settings.fit")}
                    </ToggleGroupItem>
                </ToggleGroup>
            </Field>
            {set.view !== "timeline" && (
                <Field label={t("settings.sort")} source={source("sort")}>
                    <div className="flex items-center gap-2">
                        <Select
                            value={sort.key}
                            disabled={locked("sort")}
                            onValueChange={(key) => onSort({ key: key as SortPreference["key"] })}
                        >
                            <SelectTrigger size="sm" className="w-28" aria-label={t("settings.sortKey")}>
                                <SelectValue />
                            </SelectTrigger>
                            <SelectContent>
                                {SORT_KEYS.map((key) => (
                                    <SelectItem key={key} value={key}>
                                        {SORT_LABELS[key]}
                                    </SelectItem>
                                ))}
                            </SelectContent>
                        </Select>
                        <ToggleGroup
                            type="single"
                            variant="outline"
                            size="sm"
                            value={sort.order}
                            disabled={locked("sort")}
                            aria-label={t("settings.sortOrder")}
                            onValueChange={(order) => (order === "asc" || order === "desc") && onSort({ order })}
                        >
                            <ToggleGroupItem value="asc">
                                <ArrowUpNarrowWide />
                                {ORDER_LABELS.asc}
                            </ToggleGroupItem>
                            <ToggleGroupItem value="desc">
                                <ArrowDownWideNarrow />
                                {ORDER_LABELS.desc}
                            </ToggleGroupItem>
                        </ToggleGroup>
                    </div>
                </Field>
            )}
            <Field label={t("settings.archiveOpen")} source={source("archiveOpen")}>
                <ToggleGroup
                    type="single"
                    variant="outline"
                    size="sm"
                    value={archiveOpen ?? ""}
                    disabled={locked("archiveOpen")}
                    aria-label={t("settings.archiveOpen")}
                    onValueChange={(value) => (value === "folder" || value === "viewer") && onArchiveOpen(value)}
                >
                    <ToggleGroupItem value="folder">
                        <Folder />
                        {t("settings.archiveAsFolder")}
                    </ToggleGroupItem>
                    <ToggleGroupItem value="viewer">
                        <BookOpen />
                        {t("settings.archiveInViewer")}
                    </ToggleGroupItem>
                </ToggleGroup>
            </Field>
            <LanguageField />
        </div>
    );
}

/// 表示の言語の選択。ブラウザに保存するので、サーバの設定とは別である。
function LanguageField() {
    // 選んだ言語が今の表示と同じなら画面を作り直さないので、選択の表示は自分で持つ。
    const [preference, setPreference] = useState(readLanguagePreference);
    const change = (value: string) => {
        setPreference(value as LanguagePreference);
        setLanguagePreference(value as LanguagePreference);
    };
    return (
        <Field label={t("language.label")}>
            <Select value={preference} onValueChange={change}>
                <SelectTrigger size="sm" className="w-40" aria-label={t("language.label")}>
                    <SelectValue />
                </SelectTrigger>
                <SelectContent>
                    <SelectItem value="auto">{t("language.auto")}</SelectItem>
                    <SelectItem value="en">{t("language.en")}</SelectItem>
                    <SelectItem value="ja">{t("language.ja")}</SelectItem>
                </SelectContent>
            </Select>
        </Field>
    );
}

/// 見出しと、その値の操作。A value that a folder sets names that folder beside the heading.
function Field({ label, source, children }: { label: string; source?: string; children: ReactNode }) {
    return (
        <div className="flex flex-col gap-1.5">
            <span className="flex items-baseline justify-between gap-2 text-xs font-medium text-muted-foreground">
                {label}
                {source !== undefined && (
                    <span className="min-w-0 truncate font-normal" data-folder-source>
                        {t("settings.fromFolder", { folder: source })}
                    </span>
                )}
            </span>
            {children}
        </div>
    );
}

/// Ctrl か ⌘ を押しながらのホイールと、`+`、`-` のキーで、タイルサイズを 1 段階ずつ変える。
/// 入力欄やダイアログにフォーカスがあるときは反応しない。
function useTileSizeShortcuts(enabled: boolean, tileSize: number, onChange: (tileSize: number) => void) {
    // 入力のたびに監視を付け直さないよう、最新の値を ref で持つ。
    const latest = useRef({ tileSize, onChange });
    useEffect(() => {
        latest.current = { tileSize, onChange };
    });

    useEffect(() => {
        if (!enabled) {
            return;
        }
        let lastWheel = 0;
        const apply = (direction: 1 | -1) => {
            const next = stepTileSize(latest.current.tileSize, direction);
            if (next !== latest.current.tileSize) {
                latest.current.onChange(next);
            }
        };
        const keyDown = (event: KeyboardEvent) => {
            const direction = directionFromKey(event);
            if (direction === undefined || isTypingTarget(event.target)) {
                return;
            }
            event.preventDefault();
            apply(direction);
        };
        const wheel = (event: WheelEvent) => {
            const direction = directionFromWheel(event);
            if (direction === undefined || isTypingTarget(event.target)) {
                return;
            }
            // ブラウザ全体の拡大縮小にならないよう、既定の動作を止める。
            event.preventDefault();
            if (event.timeStamp - lastWheel >= WHEEL_STEP_INTERVAL_MS) {
                lastWheel = event.timeStamp;
                apply(direction);
            }
        };
        window.addEventListener("keydown", keyDown);
        window.addEventListener("wheel", wheel, { passive: false });
        return () => {
            window.removeEventListener("keydown", keyDown);
            window.removeEventListener("wheel", wheel);
        };
    }, [enabled]);
}
