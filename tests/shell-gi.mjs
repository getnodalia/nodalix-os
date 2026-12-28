// SPDX-License-Identifier: GPL-3.0-or-later
// Both tests run in independent Node processes. No GJS installation is needed.
const name = new URL(import.meta.url).search.slice(1);
const fixture = globalThis.shellMocks.get(name);
if (!fixture)
    throw new Error('Missing shell mock for ' + name);
export default fixture;
