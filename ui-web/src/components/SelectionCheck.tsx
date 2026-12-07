import { Check } from "lucide-react";

/// The check mark in a corner of a selected tile's or list row's thumbnail (Web UI Design §3.2).
/// It sits on a filled circle with an edge of the page's color, so that it stays visible over any thumbnail.
/// Assistive technology learns of the selection from `aria-selected`, so the mark is hidden from it.
export function SelectionCheck({ className = "" }: { className?: string }) {
    return (
        <span
            aria-hidden="true"
            data-selection-check=""
            className={`pointer-events-none absolute flex size-5 items-center justify-center rounded-full bg-primary text-primary-foreground ring-2 ring-background ${className}`}
        >
            <Check className="size-3.5" strokeWidth={3} />
        </span>
    );
}
