import type { KeyboardEvent } from "react";

/// Whether a key event belongs to text composition in an IME, such as the Enter that confirms a conversion.
/// Some browsers deliver that Enter with `isComposing` false but `keyCode` 229 (Web UI Design §4.2).
export function isComposing(event: KeyboardEvent): boolean {
    return event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229;
}
