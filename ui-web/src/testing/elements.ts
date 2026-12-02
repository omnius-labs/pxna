/// The element that `selector` finds under `root`. A test that expects it fails with the selector when it is missing.
export function el<T extends Element = HTMLElement>(root: ParentNode, selector: string): T {
    const found = root.querySelector<T>(selector);
    if (found === null) throw new Error(`No element matches ${selector}`);
    return found;
}
