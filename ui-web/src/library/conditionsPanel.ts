import { useCallback, useState } from "react";

import type { WidthRange } from "./panelWidth";

/// The `localStorage` key of the conditions panel's height, in CSS px.
export const CONDITIONS_HEIGHT_KEY = "pxna.conditionsHeight";
/// The `localStorage` key of whether the conditions panel is folded, `true` or `false`.
export const CONDITIONS_FOLDED_KEY = "pxna.conditionsFolded";

/// The height of the conditions panel's body. The handle changes it between `min` and `max`.
export const CONDITIONS_HEIGHT: WidthRange = { min: 96, max: 640, initial: 280 };

/// Reads whether the panel is folded. It is unfolded when nothing is saved or the value cannot be read.
export function readConditionsFolded(): boolean {
    try {
        return window.localStorage.getItem(CONDITIONS_FOLDED_KEY) === "true";
    } catch {
        return false;
    }
}

/// Saves whether the panel is folded. Failing to save does not hinder browsing.
export function writeConditionsFolded(folded: boolean): void {
    try {
        window.localStorage.setItem(CONDITIONS_FOLDED_KEY, String(folded));
    } catch {
        // Without saving, the state holds only while this page is open.
    }
}

/// Whether the panel is folded, and a setter that saves it on this device.
/// `unfolded` starts the panel unfolded without changing what is saved, for a screen that asks for conditions to be entered.
export function useConditionsFolded(unfolded: boolean) {
    const [folded, setFolded] = useState(() => !unfolded && readConditionsFolded());
    const set = useCallback((next: boolean) => {
        setFolded(next);
        writeConditionsFolded(next);
    }, []);
    /// Unfolds for now, as a request to enter conditions does, without changing what is saved.
    const unfoldNow = useCallback(() => setFolded(false), []);
    return { folded, set, unfoldNow };
}

/// The Shelf just created, whose conditions panel is shown unfolded when it opens, once.
let unfoldFor: string | undefined;

/// Asks for the conditions panel to be unfolded the next time the saved Shelf `id` is opened, as for a Shelf just created.
export function requestPanelUnfold(id: string): void {
    unfoldFor = id;
}

/// Whether the panel of the Shelf `id` is to be unfolded, which holds once for each request.
export function takePanelUnfold(id: string): boolean {
    if (unfoldFor !== id) return false;
    unfoldFor = undefined;
    return true;
}
