// Compiles WESL just inside and just past the limits that keep the stack of the browser from
// overflowing. See `crates/bevy_shader/examples/wesl_limits.rs`.

import { expect, test } from '@playwright/test';
import { runExample } from '../run_example';

for (const profile of ['debug', 'release']) {
  test(`shader limits in ${profile}`, async ({ page }) => {
    expect(await runExample(page, `/?build=wesl_limits/${profile}`)).toEqual([]);
  });
}
