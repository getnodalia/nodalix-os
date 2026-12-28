// SPDX-License-Identifier: GPL-3.0-or-later
// Native ESM for the two GJS modules under test. Other imports use Node's resolver.
const picker = new URL('../gnome/nodalix-shell/appview.js', import.meta.url).href;
const panel = new URL('../gnome/nodalix-shell/panel.js', import.meta.url).href;
const subjects = new Set([picker, picker + '?legacy', panel]);
const fixtures = new Map(['GLib', 'Gio', 'St', 'Clutter', 'Shell'].map(name =>
    ['gi://' + name, new URL('./shell-gi.mjs?' + name, import.meta.url).href]));

export function resolve(specifier, context, next) {
    if (subjects.has(context.parentURL) && fixtures.has(specifier))
        return {url: fixtures.get(specifier), shortCircuit: true};
    return next(specifier, context);
}

export async function load(url, context, next) {
    if (!subjects.has(url))
        return next(url, context);
    const module = await next(url, {...context, format: 'module'});
    // Keep the private helpers private in the shipping shell.
    if (url === panel)
        module.source = Buffer.concat([module.source, Buffer.from('\nexport {forecasts, feed};\n')]);
    return module;
}
