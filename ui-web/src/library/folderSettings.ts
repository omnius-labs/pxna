import { type QueryClient, queryOptions, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { useEffect, useState } from "react";
import { api, problemError, unwrap } from "../api/client";
import type { components } from "../api/schema";
import { browseHref, relativePath } from "../location";
import { firstViewableEntry } from "./entries";
import { toastError } from "./notify";
import { type DisplaySet, type Preferences, type SortPreference, usePreferences, WRITE_DELAY_MS } from "./preferences";

export type FolderSetting = components["schemas"]["FolderSetting"];
export type FolderDisplayValues = components["schemas"]["DisplayValues"];
export type ArchiveOpen = components["schemas"]["ArchiveOpen"];

/// The folder settings as the client holds them. `unread` is set when they could not be read, and then nothing may be written,
/// because a write replaces a folder's whole settings and would drop the values the client has not read.
export interface FolderSettings {
    settings: FolderSetting[];
    unread: boolean;
}

/// The folder settings when they could not be read.
export const UNREAD_FOLDER_SETTINGS: FolderSettings = { settings: [], unread: true };

/// The query of every folder setting of the user. It stays fresh, as the display preferences do, so a reread never overwrites a pending write;
/// the screens read it again after they change Entries, since the daemon carries the settings with renames and moves.
export const folderSettingsQuery = queryOptions({
    queryKey: ["folderSettings"],
    queryFn: async (): Promise<FolderSettings> => ({
        settings: unwrap(await api.GET("/folder-settings")).settings,
        unread: false,
    }),
    staleTime: Infinity,
    refetchOnWindowFocus: false,
});

/// The values of folder view. The Layout of folder settings is only the grid or the list.
export interface FolderValues {
    view: "grid" | "list";
    tileSize: number;
    thumbnailShape: DisplaySet["thumbnailShape"];
    sort: SortPreference;
    archiveOpen: ArchiveOpen;
}

export type FolderValueName = keyof FolderValues;

/// Where each value of a folder comes from: the path of a folder of the same Library, or `undefined` for the display preferences.
export type FolderValueSources = Record<FolderValueName, string | undefined>;

export interface ResolvedFolderValues {
    values: FolderValues;
    sources: FolderValueSources;
}

/// The folder and the folders above it, nearest first. A path inside an archive goes up through the archive by its joined path.
export function folderChain(path: string): string[] {
    const segments = path.split("/").filter((segment) => segment !== "");
    return segments.map((_, index) => `/${segments.slice(0, segments.length - index).join("/")}`).concat("/");
}

function settingKey(libraryId: string, path: string): string {
    return `${libraryId}\u0000${path}`;
}

/// The settings of one folder, or `undefined` when it has none.
export function folderSetting(settings: FolderSettings, libraryId: string, path: string): FolderSetting | undefined {
    return settings.settings.find((setting) => setting.libraryId === libraryId && setting.path === path);
}

/// The value one folder sets, if it does.
function ownValue(
    display: FolderDisplayValues,
    name: FolderValueName,
    narrow: boolean,
): FolderValues[FolderValueName] | undefined {
    const set = narrow ? display.narrow : display.wide;
    switch (name) {
        case "view":
            return set?.view === "grid" || set?.view === "list" ? set.view : undefined;
        case "tileSize":
            return set?.tileSize;
        case "thumbnailShape":
            return set?.thumbnailShape;
        case "sort":
            return display.sort;
        case "archiveOpen":
            return display.archiveOpen;
    }
}

function preferenceValue(
    preferences: Preferences,
    name: FolderValueName,
    narrow: boolean,
): FolderValues[FolderValueName] {
    const set = narrow ? preferences.narrow : preferences.wide;
    switch (name) {
        case "view":
            return set.view === "list" ? "list" : "grid";
        case "tileSize":
            return set.tileSize;
        case "thumbnailShape":
            return set.thumbnailShape;
        case "sort":
            return preferences.sort;
        case "archiveOpen":
            return preferences.archiveOpen ?? "folder";
    }
}

const VALUE_NAMES: readonly FolderValueName[] = ["view", "tileSize", "thumbnailShape", "sort", "archiveOpen"];

/// The values of a folder, each from its own settings, then the nearest folder above that sets it, then the display preferences, the first three in the set of the screen width.
export function resolveFolderValues(
    settings: FolderSettings,
    preferences: Preferences,
    libraryId: string,
    path: string,
    narrow: boolean,
): ResolvedFolderValues {
    const chain = folderChain(path)
        .map((folder) => folderSetting(settings, libraryId, folder))
        .filter((setting) => setting !== undefined);
    const values: Partial<Record<FolderValueName, unknown>> = {};
    const sources: Partial<FolderValueSources> = {};
    for (const name of VALUE_NAMES) {
        const from = chain.find((setting) => ownValue(setting.display, name, narrow) !== undefined);
        values[name] =
            from !== undefined ? ownValue(from.display, name, narrow) : preferenceValue(preferences, name, narrow);
        sources[name] = from?.path;
    }
    return { values: values as unknown as FolderValues, sources: sources as FolderValueSources };
}

/// How an archive opens: from the Shelf when one is open and sets it, then the folder settings at or above the archive, then the display preferences.
export function resolveArchiveOpen(
    settings: FolderSettings,
    preferences: Preferences,
    libraryId: string,
    archivePath: string,
    shelf?: ArchiveOpen,
): ArchiveOpen {
    return shelf ?? resolveFolderValues(settings, preferences, libraryId, archivePath, false).values.archiveOpen;
}

/// A change of folder view's values, in the shape the menu sends it.
export interface FolderValuesPatch {
    view?: "grid" | "list";
    tileSize?: number;
    thumbnailShape?: DisplaySet["thumbnailShape"];
    sort?: Partial<SortPreference>;
    archiveOpen?: ArchiveOpen;
}

/// A folder's settings with the patch added: the per-set values in the set of the screen width, the sort whole from the value in effect, and nothing else changed.
export function patchFolderDisplay(
    display: FolderDisplayValues,
    patch: FolderValuesPatch,
    narrow: boolean,
    sortInEffect: SortPreference,
): FolderDisplayValues {
    const setPatch = {
        ...(patch.view !== undefined ? { view: patch.view } : {}),
        ...(patch.tileSize !== undefined ? { tileSize: patch.tileSize } : {}),
        ...(patch.thumbnailShape !== undefined ? { thumbnailShape: patch.thumbnailShape } : {}),
    };
    const next: FolderDisplayValues = { ...display };
    if (Object.keys(setPatch).length > 0) {
        if (narrow) next.narrow = { ...display.narrow, ...setPatch };
        else next.wide = { ...display.wide, ...setPatch };
    }
    if (patch.sort !== undefined) next.sort = { ...sortInEffect, ...patch.sort };
    if (patch.archiveOpen !== undefined) next.archiveOpen = patch.archiveOpen;
    return next;
}

interface WriterOptions {
    delayMs?: number;
    put?: (libraryId: string, path: string, display: FolderDisplayValues) => Promise<FolderSetting>;
    remove?: (libraryId: string, path: string) => Promise<void>;
    notify?: (message: string) => void;
}

async function putFolderSetting(libraryId: string, path: string, display: FolderDisplayValues): Promise<FolderSetting> {
    return unwrap(
        await api.PUT("/libraries/{libraryId}/entries/folder-settings", {
            params: { path: { libraryId }, query: { path } },
            body: { display },
            keepalive: true,
        }),
    );
}

async function deleteFolderSetting(libraryId: string, path: string): Promise<void> {
    const { error, response } = await api.DELETE("/libraries/{libraryId}/entries/folder-settings", {
        params: { path: { libraryId }, query: { path } },
    });
    // A folder that has no settings any more is already what the removal asks for.
    if (!response.ok && response.status !== 404) throw problemError(response.status, error);
}

interface PendingFolder {
    libraryId: string;
    path: string;
    timer: ReturnType<typeof setTimeout> | undefined;
    saving: boolean;
    /// The write being sent, which a removal waits for so the server receives them in order.
    writing: Promise<void> | undefined;
    /// Set when the folder's settings are removed, so a write still being sent leaves the cache alone.
    removed: boolean;
    /// The settings last saved, or `undefined` when the folder had none, taken when the first change arrives.
    saved: FolderSetting | undefined;
}

/// Writes the folder settings as the display preferences are written: the cache changes first, and the whole of a folder's settings is sent once changes to it stop.
/// When a write fails, that folder returns to the settings last saved and a toast notifies.
export class FolderSettingsWriter {
    private readonly pending = new Map<string, PendingFolder>();

    constructor(
        private readonly client: QueryClient,
        private readonly options: WriterOptions = {},
    ) {}

    private current(): FolderSettings {
        return this.client.getQueryData(folderSettingsQuery.queryKey) ?? UNREAD_FOLDER_SETTINGS;
    }

    private replace(libraryId: string, path: string, setting: FolderSetting | undefined): void {
        const current = this.current();
        const others = current.settings.filter((item) => !(item.libraryId === libraryId && item.path === path));
        this.client.setQueryData(folderSettingsQuery.queryKey, {
            ...current,
            settings: setting === undefined ? others : [...others, setting],
        });
    }

    /// Puts the folder's settings changed by `change` into the cache and schedules the write. Nothing is written while the settings are unread.
    update(libraryId: string, path: string, change: (display: FolderDisplayValues) => FolderDisplayValues): void {
        const current = this.current();
        if (current.unread) return;
        const key = settingKey(libraryId, path);
        const before = folderSetting(current, libraryId, path);
        let entry = this.pending.get(key);
        if (entry === undefined) {
            entry = {
                libraryId,
                path,
                timer: undefined,
                saving: false,
                writing: undefined,
                removed: false,
                saved: before,
            };
            this.pending.set(key, entry);
        }
        this.replace(libraryId, path, { libraryId, path, display: change(before?.display ?? {}) });
        this.schedule(key, entry);
    }

    /// Removes the folder's settings. Pending changes to it are dropped; when the removal fails, the settings stay and a toast notifies.
    async remove(libraryId: string, path: string): Promise<boolean> {
        if (this.current().unread) return false;
        const key = settingKey(libraryId, path);
        const entry = this.pending.get(key);
        if (entry !== undefined) {
            clearTimeout(entry.timer);
            entry.removed = true;
            this.pending.delete(key);
            await entry.writing?.catch(() => undefined);
        }
        try {
            await (this.options.remove ?? deleteFolderSetting)(libraryId, path);
            this.replace(libraryId, path, undefined);
            return true;
        } catch {
            this.notify(t("errors.folderSettingsResetFailed"));
            return false;
        }
    }

    /// Sends every pending write without waiting. Used when the page is left.
    flush(): void {
        for (const [key, entry] of this.pending) {
            if (entry.timer === undefined) continue;
            clearTimeout(entry.timer);
            entry.timer = undefined;
            void this.write(key, entry);
        }
    }

    private schedule(key: string, entry: PendingFolder): void {
        clearTimeout(entry.timer);
        entry.timer = setTimeout(() => {
            entry.timer = undefined;
            void this.write(key, entry);
        }, this.options.delayMs ?? WRITE_DELAY_MS);
    }

    private async write(key: string, entry: PendingFolder): Promise<void> {
        if (entry.saving) {
            this.schedule(key, entry);
            return;
        }
        const next = folderSetting(this.current(), entry.libraryId, entry.path);
        if (next === undefined) return;
        entry.saving = true;
        entry.writing = this.send(key, entry, next.display);
        await entry.writing;
        entry.writing = undefined;
    }

    private async send(key: string, entry: PendingFolder, display: FolderDisplayValues): Promise<void> {
        try {
            const saved = await (this.options.put ?? putFolderSetting)(entry.libraryId, entry.path, display);
            entry.saved = saved;
            if (entry.removed) return;
            // Unless another change is waiting, the saved settings go into the cache, so a reread that answered before the write does not stay.
            if (entry.timer === undefined) {
                this.pending.delete(key);
                this.replace(entry.libraryId, entry.path, saved);
            }
        } catch {
            clearTimeout(entry.timer);
            entry.timer = undefined;
            if (entry.removed) return;
            this.pending.delete(key);
            this.replace(entry.libraryId, entry.path, entry.saved);
            this.notify(t("errors.folderSettingsSaveFailed"));
        } finally {
            entry.saving = false;
        }
    }

    private notify(message: string): void {
        (this.options.notify ?? ((text) => void toastError(text)))(message);
    }
}

const writers = new WeakMap<QueryClient, FolderSettingsWriter>();

/// One writer per `QueryClient`, shared by the menu and the list header, so a folder's changes are gathered in one write.
export function folderSettingsWriterFor(client: QueryClient): FolderSettingsWriter {
    let writer = writers.get(client);
    if (writer === undefined) {
        const created = new FolderSettingsWriter(client);
        window.addEventListener("pagehide", () => created.flush());
        writers.set(client, created);
        writer = created;
    }
    return writer;
}

/// Reads the folder settings again, as after the web client changes Entries.
/// When the reread fails, the gate holds them as unread, so nothing writes values the client may not have read.
export async function refreshFolderSettings(client: QueryClient): Promise<void> {
    await client.invalidateQueries({ queryKey: folderSettingsQuery.queryKey });
}

/// What folder view and its settings menu read about the current folder.
export interface FolderDisplayState {
    values: FolderValues;
    sources: FolderValueSources;
    /// Whether the folder settings could not be read, in which case the switch and the reset are not offered.
    unread: boolean;
    /// Whether the current folder has its own settings.
    own: boolean;
    /// The switch "このフォルダ以下に保存". It is never on while the folder settings are unread.
    saveForFolder: boolean;
    setSaveForFolder: (on: boolean) => void;
    /// The values that cannot be changed now: those a folder sets while the switch is off.
    locked: Record<FolderValueName, boolean>;
    /// Changes values: into the current folder's settings while the switch is on, or else into the display preferences, skipping the locked values.
    change: (patch: FolderValuesPatch) => void;
    /// Removes the current folder's settings and turns the switch off. Nothing changes when the removal fails.
    reset: () => Promise<void>;
}

/// The resolved values of a folder in folder view and where its changes go.
/// The switch starts on exactly when the folder has its own settings, and is decided again when the folder changes.
export function useFolderDisplay(libraryId: string, path: string): FolderDisplayState {
    const client = useQueryClient();
    const { data } = useQuery(folderSettingsQuery);
    const settings = data ?? UNREAD_FOLDER_SETTINGS;
    const { preferences, narrow, updateSet, updateSort, updateArchiveOpen } = usePreferences();
    const writer = folderSettingsWriterFor(client);
    useEffect(() => () => writer.flush(), [writer]);

    const { values, sources } = resolveFolderValues(settings, preferences, libraryId, path, narrow);
    const own = folderSetting(settings, libraryId, path) !== undefined;
    const key = settingKey(libraryId, path);
    const [state, setState] = useState({ key, on: own });
    let on = state.on;
    if (state.key !== key) {
        on = own;
        setState({ key, on: own });
    }
    const saveForFolder = on && !settings.unread;
    const locked = Object.fromEntries(
        VALUE_NAMES.map((name) => [name, !saveForFolder && sources[name] !== undefined]),
    ) as Record<FolderValueName, boolean>;

    return {
        values,
        sources,
        unread: settings.unread,
        own,
        saveForFolder,
        setSaveForFolder: (next) => setState({ key, on: next }),
        locked,
        change: (patch) => {
            if (saveForFolder) {
                writer.update(libraryId, path, (display) => patchFolderDisplay(display, patch, narrow, values.sort));
                return;
            }
            const setPatch = {
                ...(patch.view !== undefined && !locked.view ? { view: patch.view } : {}),
                ...(patch.tileSize !== undefined && !locked.tileSize ? { tileSize: patch.tileSize } : {}),
                ...(patch.thumbnailShape !== undefined && !locked.thumbnailShape
                    ? { thumbnailShape: patch.thumbnailShape }
                    : {}),
            };
            if (Object.keys(setPatch).length > 0) updateSet(setPatch);
            if (patch.sort !== undefined && !locked.sort) updateSort(patch.sort);
            if (patch.archiveOpen !== undefined && !locked.archiveOpen) updateArchiveOpen(patch.archiveOpen);
        },
        reset: async () => {
            if (await writer.remove(libraryId, path)) setState({ key, on: false });
        },
    };
}

/// How the menu and the list headers name the folder a value comes from: the Library's name, then the folder's path.
export function folderSettingLabel(libraryName: string, path: string): string {
    return path === "/" ? libraryName : `${libraryName}${path}`;
}

/// How archives open on a screen, and opening them.
export interface ArchiveOpening {
    /// Whether the archive opens in the viewer.
    opensInViewer: (libraryId: string, path: string) => boolean;
    /// Opens the archive as it resolves: in the viewer at its first image or video, or as a folder.
    open: (libraryId: string, path: string) => Promise<void>;
    /// Opens the archive as a folder, whatever the setting.
    openAsFolder: (libraryId: string, path: string) => void;
}

/// Opens archives by how archives open, resolved from `shelf` when a Shelf sets it, then the folder settings at or above the archive, then the display preferences.
/// Opening in the viewer pushes folder view of the archive with the viewer at its first image or video, in the archive's own sort;
/// when it has none, or that cannot be read, the archive's listing is shown.
/// `openFolder` replaces where an archive that opens as a folder goes, which a normal Shelf makes its node.
export function useArchiveOpening(
    shelf?: ArchiveOpen,
    openFolder?: (libraryId: string, path: string) => void,
): ArchiveOpening {
    const navigate = useNavigate();
    const { data } = useQuery(folderSettingsQuery);
    const settings = data ?? UNREAD_FOLDER_SETTINGS;
    const { preferences, narrow } = usePreferences();
    const opensInViewer = (libraryId: string, path: string) =>
        resolveArchiveOpen(settings, preferences, libraryId, path, shelf) === "viewer";
    const openAsFolder =
        openFolder ?? ((libraryId: string, path: string) => void navigate({ href: browseHref({ libraryId, path }) }));
    return {
        opensInViewer,
        openAsFolder,
        open: async (libraryId, path) => {
            if (!opensInViewer(libraryId, path)) {
                openAsFolder(libraryId, path);
                return;
            }
            const { sort } = resolveFolderValues(settings, preferences, libraryId, path, narrow).values;
            let first: string | undefined;
            try {
                first = await firstViewableEntry(libraryId, path, sort);
            } catch {
                first = undefined;
            }
            await navigate({
                href: browseHref({
                    libraryId,
                    path,
                    ...(first === undefined ? {} : { view: relativePath(path, first) }),
                }),
            });
        },
    };
}
