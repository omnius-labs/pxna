import { useCallback, useEffect, useState, useSyncExternalStore } from "react";

import type { SearchConditions } from "../location";
import { isTypingTarget } from "./shortcuts";

/// The place whose search bar is to be opened when it is shown, which "このフォルダ内を検索" asks for before it moves there.
let requestedPlace: string | undefined;
const requestListeners = new Set<() => void>();

/// Asks for the search bar of `place` to be open, with its field focused, once the screen of that place shows. `place` is what `useSearchBar` is given.
export function requestSearchBar(place: string): void {
    requestedPlace = place;
    for (const listener of requestListeners) listener();
}

function subscribeRequest(listener: () => void): () => void {
    requestListeners.add(listener);
    return () => {
        requestListeners.delete(listener);
    };
}

/// The place name of a folder, which `useSearchBar` is given in folder view.
export function folderPlace(libraryId: string, path: string): string {
    return `folder:${libraryId}:${path}`;
}

/// The place name of a Shelf and its node.
export function shelfPlace(id: string, node: string | undefined): string {
    return `shelf:${id}:${node ?? ""}`;
}

interface SearchBarOptions {
    /// The folder, or the Shelf and its node, that is listed. Moving to another place closes the bar.
    place: string;
    /// The search in the URL of the place, which opens the bar when there is one.
    search: SearchConditions | undefined;
    /// The search bar belongs to the wide screen's `/`; the narrow screen opens it with the header's button.
    narrow: boolean;
    /// Replaces the URL of the place with this search, or without one, which does not push onto history.
    write: (next: SearchConditions | undefined) => void;
}

/// The state of the search bar of a place: whether it is shown, and when its field is to be focused.
/// It is shown while the URL has a search or the owner opened it, and moving to another place closes it. A place's URL is the only home of its search.
export function useSearchBar({ place, search, narrow, write }: SearchBarOptions) {
    const [open, setOpen] = useState(false);
    const [focusRequest, setFocusRequest] = useState(0);
    // Correct it while drawing, because correcting it in an effect redraws twice.
    const [seenPlace, setSeenPlace] = useState(place);
    if (place !== seenPlace) {
        setSeenPlace(place);
        setOpen(false);
    }
    const show = useCallback(() => {
        setOpen(true);
        setFocusRequest((count) => count + 1);
    }, []);

    const requested = useSyncExternalStore(subscribeRequest, () => requestedPlace);
    useEffect(() => {
        if (requested !== place) return;
        requestedPlace = undefined;
        show();
    }, [requested, place, show]);

    useEffect(() => {
        if (narrow) return;
        const keyDown = (event: KeyboardEvent) => {
            if (
                event.key !== "/" ||
                event.altKey ||
                event.ctrlKey ||
                event.metaKey ||
                isTypingTarget(event.target) ||
                document.querySelector('[role="dialog"], [role="alertdialog"]')
            )
                return;
            event.preventDefault();
            show();
        };
        window.addEventListener("keydown", keyDown);
        return () => window.removeEventListener("keydown", keyDown);
    }, [narrow, show]);

    return {
        visible: open || search !== undefined,
        focusRequest,
        show,
        /// Closes the bar and clears the search.
        close: () => {
            setOpen(false);
            if (search !== undefined) write(undefined);
        },
        /// Applies a change of the search. The bar stays open even when the change leaves no query in the URL.
        change: (next: SearchConditions) => {
            setOpen(true);
            write(next);
        },
    };
}
