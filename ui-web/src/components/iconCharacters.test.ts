import { expect, it } from "vitest";

// Web UI Design §4.3: icons come from Lucide, never from text characters, whose shape and size change with the font.
const ICON_CHARACTERS = /^[‹›×▶▾▸◀▲▼]$/u;

it("draws no icon with a text character", () => {
    const sources = import.meta.glob<string>(
        ["./**/*.tsx", "../pages/**/*.tsx", "!./**/*.test.tsx", "!../**/*.test.tsx"],
        {
            query: "?raw",
            import: "default",
            eager: true,
        },
    );
    expect(Object.keys(sources).length).toBeGreaterThan(50);
    const found = Object.entries(sources).flatMap(([path, text]) =>
        text
            .split("\n")
            .map((line, index) => ({ line: line.trim(), at: `${path}:${index + 1}` }))
            // A character alone in JSX text, or alone in a string literal that a component renders.
            .filter(({ line }) => ICON_CHARACTERS.test(line) || /["'`][‹›×▶▾▸◀▲▼]["'`]/u.test(line))
            .map(({ at }) => at),
    );
    expect(found).toEqual([]);
});
