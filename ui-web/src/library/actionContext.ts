import { createContext, useContext } from "react";
import type { ArchiveOpening } from "./folderSettings";
import type { Selection } from "./selection";

/// A new folder is made in `parent`, a Library-relative path of `libraryId`, which a screen over several Libraries gives and a screen of one Library leaves out.
export type EntryEditing =
    | { type: "create"; parent: string; libraryId?: string }
    | { type: "rename"; path: string; folder: boolean };
export interface EntryActionState {
    libraryId: string;
    folderPath?: string;
    libraryReadonly: boolean;
    narrow: boolean;
    canCreate: boolean;
    selection: Selection;
    setSelection(selection: Selection): void;
    editing?: EntryEditing;
    cut?(): void;
    copy?(): void;
    create(): void;
    finish(): void;
    rename?: () => void;
    delete?: () => void;
    downloadHref?: string;
    /// Library を横断する画面（タイムラインと検索）の操作か。今のフォルダがないので、新しいフォルダ、貼り付け、ドラッグでの移動は出さない。
    crossLibrary?: boolean;
    /// A screen over several Libraries that has a current folder, the open node of a normal Shelf, gives it here; new folder, paste, and upload go into it.
    /// Without it, such a screen has none, and the screen of one Library has the folder of `libraryId` and `folderPath`.
    destination?: { libraryId: string; path: string };
    /// Whether a Library is read-only, for a screen over several Libraries, whose `libraryReadonly` only says whether the selection is in one.
    readonlyLibrary?: (libraryId: string) => boolean;
    /// Whether the Entries of a screen over several Libraries can be dragged onto folder tiles and the tree. The screen of one Library always can.
    drag?: boolean;
    /// 選んだ Entry の親フォルダを、フォルダ表示で開く。
    reveal?: () => void;
    /// Adds a folder or an archive to the open normal Shelf's excluded places, which is offered in its listing's context menu.
    ignore?: (place: { libraryId: string; path: string }) => void;
    /// How archives open on this screen. An archive that opens in the viewer offers opening it as a folder.
    archives?: Pick<ArchiveOpening, "opensInViewer" | "openAsFolder">;
}
export const EntryActionContext = createContext<EntryActionState | undefined>(undefined);
export const useEntryActions = () => useContext(EntryActionContext);
/// The current folder that new folder, paste, and upload go into, or `undefined` where the screen has none.
export function currentFolder(state: EntryActionState): { libraryId: string; path: string } | undefined {
    if (state.crossLibrary) return state.destination;
    return { libraryId: state.libraryId, path: state.folderPath ?? "/" };
}
export function actionAvailability(state: EntryActionState) {
    const writable =
        !state.libraryReadonly &&
        state.selection.items.size > 0 &&
        [...state.selection.items.values()].every((item) => !item.readonly);
    return {
        create: state.canCreate,
        rename: writable && state.selection.items.size === 1 && !!state.rename,
        delete: writable && !!state.delete,
        download:
            state.selection.items.size === 1 && ![...state.selection.items.values()][0]?.folder && !!state.downloadHref,
    };
}
