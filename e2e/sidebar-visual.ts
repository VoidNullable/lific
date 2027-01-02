// Browser-resolved colors, not a duplicate of the CSS color-mix implementation.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import type { Page } from "playwright";

export const accents = ["indigo", "teal", "rose", "amber", "green", "violet"];

export async function appearance(page: Page, theme: string, accent = "indigo", scale = "md", compact = false) {
  await page.evaluate(({ theme, accent, scale, compact }) => {
    const html = document.documentElement;
    html.classList.toggle("dark", theme === "dark");
    html.classList.toggle("density-compact", compact);
    html.dataset.accent = accent;
    html.dataset.fontScale = scale;
  }, { theme, accent, scale, compact });
}

export async function sidebarContrast(page: Page, selector = "aside") {
  return page.locator(selector).evaluate(root => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
    function rgb(color: string): number[] {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = color;
      ctx.fillRect(0, 0, 1, 1);
      return [...ctx.getImageData(0, 0, 1, 1).data];
    }
    function background(el: Element | null): number[] {
      if (!el) return [255, 255, 255, 255];
      const fg = rgb(getComputedStyle(el).backgroundColor);
      if (fg[3] === 255) return fg;
      const bg = background(el.parentElement), alpha = fg[3] / 255;
      return fg.slice(0, 3).map((v, i) => v * alpha + bg[i] * (1 - alpha)).concat(255);
    }
    function ratio(a: number[], b: number[]) {
      const luminance = (c: number[]) => c.slice(0, 3).map(v => {
        v /= 255;
        return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
      }).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
      const l1 = luminance(a), l2 = luminance(b);
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    }
    // An emoji paints in its own colors, so CSS text color says nothing about it.
    const pictograph = /^[\p{Extended_Pictographic}\p{Emoji_Modifier}\u200d\ufe0f\s]+$/u;
    // The root itself counts, so one menu row can be measured on its own.
    const rows = [root as HTMLElement, ...root.querySelectorAll<HTMLElement>("*")].filter(el =>
      el.getClientRects().length && !el.closest('[hidden], [inert]') &&
      [...el.childNodes].some(n => n.nodeType === Node.TEXT_NODE && n.textContent?.trim() && !pictograph.test(n.textContent)),
    ).map(el => ({
      label: el.textContent!.trim().slice(0, 60),
      ratio: ratio(rgb(getComputedStyle(el).color), background(el)),
    }));
    const selected = root.querySelector<HTMLElement>('.sidebar-destination[aria-current="page"]');
    const avatar = root.querySelector<HTMLElement>(".sidebar-avatar, .dock-avatar");
    // Resolve the marker/focus token through an actual CSS property.
    const probe = document.createElement("span");
    probe.style.color = "var(--sidebar-accent)";
    root.append(probe);
    const accent = rgb(getComputedStyle(probe).color);
    probe.remove();
    return {
      minimumText: Math.min(...rows.map(row => row.ratio)),
      weakestText: rows.reduce((a, b) => a.ratio < b.ratio ? a : b),
      selectedText: selected ? ratio(rgb(getComputedStyle(selected).color), background(selected)) : null,
      avatarText: avatar ? ratio(rgb(getComputedStyle(avatar).color), background(avatar)) : null,
      marker: ratio(accent, background(root)),
      focusOnSelection: ratio(accent, background(selected ?? root)),
      selectedFill: selected ? rgb(getComputedStyle(selected).backgroundColor) : null,
    };
  });
}

/** The dock's current view against a hovered neutral one, then the project
 *  browser's tree with the current project, in every theme and accent. */
export async function checkSidebarContrast(page: Page, directory: string) {
  const results = [];
  const dock = "aside.desktop-sidebar [data-dock]";
  const panel = "[data-project-switcher]";
  const selected = page.locator(`${dock} .dock-views [aria-current="page"]`);
  const neutral = page.locator(`${dock} [data-dock-group="library"]`);
  for (const theme of ["light", "dark"]) for (const accent of accents) {
    await appearance(page, theme, accent);
    await neutral.hover();
    // Let the real hover transition finish before sampling its background.
    await page.waitForTimeout(180);
    const result = { theme, accent, ...await sidebarContrast(page, dock) };
    assert.ok(result.minimumText >= 4.5, JSON.stringify(result));
    assert.ok(result.selectedText !== null && result.selectedText >= 4.5, JSON.stringify(result));
    assert.ok(result.marker >= 3 && result.focusOnSelection >= 3, JSON.stringify(result));
    assert.notEqual(await selected.evaluate(el => getComputedStyle(el).backgroundColor),
      await neutral.evaluate(el => getComputedStyle(el).backgroundColor), "Selection differs from hover");
    results.push(result);
  }
  await page.locator("aside.desktop-sidebar [data-dock-switch]").click();
  await page.locator(`${panel}[role="dialog"]`).waitFor();
  const project = page.locator(`${panel} [data-sidebar-project="1"]`);
  const other = page.locator(`${panel} [data-sidebar-project="2"]`);
  for (const theme of ["light", "dark"]) for (const accent of accents) {
    await appearance(page, theme, accent);
    await page.mouse.move(900, 600);
    await page.waitForTimeout(180);
    const result = { theme, accent, browser: true, ...await sidebarContrast(page, panel) };
    assert.ok(result.minimumText >= 4.5, JSON.stringify(result));
    assert.ok(result.marker >= 3, JSON.stringify(result));
    assert.notEqual(await project.evaluate(el => getComputedStyle(el.parentElement!).backgroundColor),
      await other.evaluate(el => getComputedStyle(el.parentElement!).backgroundColor), "The current project's row is marked");
    results.push(result);
  }
  await page.keyboard.press("Escape");
  await page.locator(panel).waitFor({ state: "hidden" });
  const groups = await checkGroupContrast(page, dock);
  await Bun.write(resolve(directory, "sidebar-contrast.json"), JSON.stringify(results, null, 2));
  await Bun.write(resolve(directory, "sidebar-group-contrast.json"), JSON.stringify(groups, null, 2));
  console.table(results.map(({ theme, accent, minimumText, selectedText, avatarText, marker }) =>
    ({ theme, accent, minimumText: minimumText.toFixed(2), selectedText: selectedText?.toFixed(2), avatarText: avatarText?.toFixed(2), marker: marker.toFixed(2) })));
}

/** Text contrast of one element's own text, its weakest run. */
function textContrast(page: Page, selector: string) {
  return sidebarContrast(page, selector).then(r => r.minimumText);
}

/** The expanded dock's inline groups in every theme and accent: readable
 *  rows, a readable current leaf, and Planning's populated rows set apart
 *  from unused ones. Groups open by default. */
export async function checkGroupContrast(page: Page, dock: string, themes = ["light", "dark"], accentList = accents) {
  const results = [];
  for (const theme of themes) for (const accent of accentList) {
    await appearance(page, theme, accent);
    for (const section of ["issues", "planning", "library"]) {
      const selector = `#dock-group-${section}`;
      if (section === "planning") await page.waitForFunction(() =>
        document.querySelector('#dock-group-planning [data-dock-leaf="features"]')?.tagName === "BUTTON");
      await page.mouse.move(1, 1);
      await page.waitForTimeout(180);
      const result: Record<string, unknown> = { theme, accent, section, ...await sidebarContrast(page, selector) };
      assert.ok((result.minimumText as number) >= 4.5, JSON.stringify(result));
      const current = page.locator(`${selector} [data-dock-leaf][aria-current="page"]`);
      if (await current.count()) {
        const id = await current.getAttribute("data-dock-leaf");
        result.current = await textContrast(page, `${selector} [data-dock-leaf="${id}"]`);
        assert.ok((result.current as number) >= 4.5, JSON.stringify(result));
      }
      if (section === "planning") {
        result.populated = await textContrast(page, `${selector} [data-dock-leaf="plans"]`);
        result.unused = await textContrast(page, `${selector} [data-dock-leaf="features"]`);
        assert.ok((result.unused as number) >= 4.5, `Unused rows stay readable: ${JSON.stringify(result)}`);
        assert.ok((result.populated as number) > (result.unused as number), `Populated rows stand out from unused ones: ${JSON.stringify(result)}`);
      }
      results.push(result);
    }
  }
  assert.ok(await page.locator(`${dock} .dock-views`).count() > 0, "The expanded dock renders inline groups");
  return results;
}

/** Every dock menu in every theme and accent: readable rows, a readable
 *  current leaf, and Planning's populated rows set apart from unused ones.
 *  `triggers` selects the three menu triggers (desktop rows, strip tiles or
 *  phone tabs). Planning expects the fixture's populated Plans and unused
 *  Features. Leaves each menu closed. */
export async function checkMenuContrast(page: Page, triggers: string, themes = ["light", "dark"], accentList = accents) {
  const results = [];
  for (const theme of themes) for (const accent of accentList) {
    await appearance(page, theme, accent);
    for (const section of ["issues", "planning", "library"]) {
      const trigger = page.locator(`${triggers}[data-dock-menu-trigger="${section}"]`);
      await trigger.click();
      const selector = `[data-dock-menu="${section}"]`;
      await page.locator(selector).waitFor();
      if (section === "planning") await page.waitForFunction(() => document.querySelector('[data-dock-menu] [data-dock-leaf="features"]')?.tagName === "BUTTON");
      await page.mouse.move(1, 1);
      await page.waitForTimeout(180);
      const result: Record<string, unknown> = { theme, accent, section, ...await sidebarContrast(page, selector) };
      assert.ok((result.minimumText as number) >= 4.5, JSON.stringify(result));
      const current = page.locator(`${selector} [data-dock-leaf][aria-current="page"]`);
      if (await current.count()) {
        const id = await current.getAttribute("data-dock-leaf");
        result.current = await textContrast(page, `${selector} [data-dock-leaf="${id}"]`);
        assert.ok((result.current as number) >= 4.5, JSON.stringify(result));
      }
      if (section === "planning") {
        result.populated = await textContrast(page, `${selector} [data-dock-leaf="plans"]`);
        result.unused = await textContrast(page, `${selector} [data-dock-leaf="features"]`);
        assert.ok((result.unused as number) >= 4.5, `Unused rows stay readable: ${JSON.stringify(result)}`);
        assert.ok((result.populated as number) > (result.unused as number), `Populated rows stand out from unused ones: ${JSON.stringify(result)}`);
      }
      results.push(result);
      await page.keyboard.press("Escape");
      await page.locator(selector).waitFor({ state: "hidden" });
    }
  }
  return results;
}

export async function loadVisualFonts(page: Page) {
  await page.addStyleTag({ url: "https://fonts.googleapis.com/css2?family=Space+Grotesk:wght@400;500;600;700&family=DM+Sans:ital,opsz,wght@0,9..40,300..700;1,9..40,300..700&display=swap" });
  await page.evaluate(async () => {
    await Promise.all([document.fonts.load('500 13px "DM Sans"'), document.fonts.load('500 18px "Space Grotesk"')]);
    if (!document.fonts.check('500 13px "DM Sans"') || !document.fonts.check('500 18px "Space Grotesk"')) throw new Error("Visual fonts did not load");
  });
}

/** No element of the dock may scroll sideways. */
function noSidewaysScroll(page: Page, selector: string) {
  return page.locator(selector).evaluate(root => [root, ...root.querySelectorAll("*")]
    .filter(el => el.getClientRects().length && el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX))
    .map(el => el.className.toString()));
}

export async function desktopScreenshots(page: Page, directory: string, widths: number[]) {
  await loadVisualFonts(page);
  const handle = page.getByRole("separator", { name: "Resize sidebar" });
  for (const theme of ["light", "dark"]) {
    for (const width of widths) {
      await handle.dblclick();
      await handle.focus();
      const start = Number(await handle.getAttribute("aria-valuenow"));
      while (Math.abs(Number(await handle.getAttribute("aria-valuenow")) - width) >= 10)
        await page.keyboard.press(width > start ? "ArrowRight" : "ArrowLeft");
      for (const scale of ["sm", "md", "lg"]) for (const compact of [false, true]) {
        await appearance(page, theme, "indigo", scale, compact);
        await page.mouse.move(900, 100);
        await page.locator("#route").click();
        await page.screenshot({ path: resolve(directory, `desktop-${theme}-${width}-${scale}-${compact ? "compact" : "comfortable"}.png`) });
        assert.deepEqual(await noSidewaysScroll(page, "aside.desktop-sidebar"), [], "Dock must not scroll horizontally");
      }
      await appearance(page, theme);
    }
  }
  for (const theme of ["light", "dark"]) {
    await appearance(page, theme);
    for (const section of ["issues", "planning", "library"]) {
      const group = page.locator(`aside.desktop-sidebar [data-dock-group="${section}"]`);
      await group.click();
      await group.click();
      await page.mouse.move(900, 100);
      await page.waitForTimeout(180);
      await page.screenshot({ path: resolve(directory, `desktop-group-column-${section}-${theme}.png`) });
      assert.deepEqual(await noSidewaysScroll(page, "aside.desktop-sidebar"), [], "Inline groups must not scroll horizontally");
    }
  }
  await page.getByRole("button", { name: "Collapse sidebar", exact: true }).click();
  for (const theme of ["light", "dark"]) {
    await appearance(page, theme);
    for (const section of ["issues", "planning", "library"]) {
      await page.locator(`aside.desktop-sidebar [data-dock-menu-trigger="${section}"]`).click();
      const menu = page.locator(`[data-dock-menu="${section}"]`);
      await menu.waitFor();
      await page.mouse.move(900, 100);
      await page.waitForTimeout(180);
      await page.screenshot({ path: resolve(directory, `desktop-menu-strip-${section}-${theme}.png`) });
      assert.deepEqual(await noSidewaysScroll(page, `[data-dock-menu="${section}"]`), [], "Menus must not scroll horizontally");
      await page.keyboard.press("Escape");
      await menu.waitFor({ state: "hidden" });
    }
  }
  await page.getByRole("button", { name: "Expand sidebar", exact: true }).click();
  await appearance(page, "light");
  // The project browser over the dock, with several projects expanded.
  await page.locator("aside.desktop-sidebar [data-dock-switch]").click();
  const panel = page.locator('[data-project-switcher][role="dialog"]');
  await panel.waitFor();
  await panel.locator('button[aria-label="Expand Two"]').click();
  await panel.locator('button[aria-label="Expand Four"]').click();
  for (const theme of ["light", "dark"]) {
    await appearance(page, theme);
    for (const position of ["top", "bottom"]) {
      await panel.locator(".sidebar-scroll").evaluate((el, position) => el.scrollTop = position === "top" ? 0 : el.scrollHeight, position);
      await page.screenshot({ path: resolve(directory, `desktop-browser-expanded-${theme}-${position}.png`) });
      assert.deepEqual(await noSidewaysScroll(page, "[data-project-switcher]"), [], "Browser must not scroll horizontally");
    }
  }
  await page.keyboard.press("Escape");
}

async function touchGeometry(page: Page, selector: string) {
  const failures = await page.locator(selector).evaluate(root => [...root.querySelectorAll<HTMLElement>("a, button")]
    .filter(el => el.getClientRects().length && !el.closest("[inert], [hidden]"))
    .flatMap(el => {
      const b = el.getBoundingClientRect();
      const siblings = [...el.parentElement!.children].filter(sibling => sibling !== el && sibling.matches("a, button"));
      const overlap = siblings.some(sibling => {
        const other = sibling.getBoundingClientRect();
        return Math.min(b.right, other.right) - Math.max(b.left, other.left) > 1 &&
          Math.min(b.bottom, other.bottom) - Math.max(b.top, other.top) > 1;
      });
      return b.width < 44 || b.height < 44 || b.x < 0 || b.right > innerWidth || overlap
        ? [{ label: el.getAttribute("aria-label") ?? el.textContent, x: b.x, width: b.width, height: b.height }] : [];
    }));
  assert.deepEqual(failures, [], "Every mobile control retains a non-overlapping, in-bounds 44px touch target");
  const mainRows = page.locator(`${selector} .mobile-project-row, ${selector} nav .sidebar-destination`);
  assert.ok(await mainRows.evaluateAll(rows => rows.every(el => el.getBoundingClientRect().height >= 48)), "Main navigation keeps 48px or larger rows at every text size");
  assert.ok((await page.locator(`${selector} nav`).evaluateAll(els => els.map(el => el.scrollWidth <= el.clientWidth))).every(Boolean),
    "No horizontal mobile navigation scroll");
}

export async function mobileVisualChecks(page: Page, directory: string, screenshots: boolean) {
  if (screenshots) await loadVisualFonts(page);
  const root = page.locator("[data-mobile-root]");
  const project = page.locator("[data-mobile-project]");
  const depth = (n: number) => page.waitForFunction(n => history.state?.lificMobileNav?.depth === n, n);
  await page.getByRole("button", { name: /^Open navigation: .+/ }).click();
  await depth(1);
  const results = [];
  for (const theme of ["light", "dark"]) for (const accent of accents) {
    await appearance(page, theme, accent);
    await page.waitForFunction(() => new DOMMatrix(getComputedStyle(document.querySelector('[data-mobile-nav]')!).transform).m41 === 0);
    const rootResult = await sidebarContrast(page, "[data-mobile-root]");
    assert.ok(rootResult.minimumText >= 4.5, JSON.stringify({ theme, accent, rootResult }));
    await root.getByRole("button", { name: "Open One navigation", exact: true }).click(); await depth(2);
    const projectResult = await sidebarContrast(page, "[data-mobile-project]");
    assert.ok(projectResult.minimumText >= 4.5 && projectResult.focusOnSelection >= 3, JSON.stringify({ theme, accent, projectResult }));
    results.push({ theme, accent, root: rootResult, project: projectResult });
    await page.keyboard.press("Escape"); await depth(1);
  }
  await Bun.write(resolve(directory, "mobile-sidebar-contrast.json"), JSON.stringify(results, null, 2));
  for (const theme of ["light", "dark"]) for (const scale of ["sm", "md", "lg"]) for (const compact of [false, true]) {
    await appearance(page, theme, "indigo", scale, compact);
    await touchGeometry(page, "[data-mobile-root]");
    const suffix = `${theme}-${scale}-${compact ? "compact" : "comfortable"}`;
    if (screenshots) {
      await root.getByText(/^v\d/).click();
      await page.screenshot({ path: resolve(directory, `mobile-root-${suffix}.png`) });
    }
    await root.getByRole("button", { name: "Open One navigation", exact: true }).click(); await depth(2);
    await touchGeometry(page, "[data-mobile-project]");
    const selected = project.locator('nav a[aria-current="page"]');
    assert.equal(await selected.count(), 1, "Exactly one selected destination");
    if (screenshots) {
      await project.locator("h2").click();
      await page.screenshot({ path: resolve(directory, `mobile-project-${suffix}.png`) });
    }
    await page.keyboard.press("Escape"); await depth(1);
  }
  await page.keyboard.press("Escape"); await depth(0);
  await appearance(page, "light");

  // The dock menus above the phone tabs: contrast in every theme and accent,
  // then touch targets and screenshots at every text size and density.
  const tabs = "[data-mobile-dock] [data-dock-tab]";
  const menus = await checkMenuContrast(page, tabs);
  await Bun.write(resolve(directory, "mobile-menu-contrast.json"), JSON.stringify(menus, null, 2));
  const viewport = page.viewportSize()!;
  for (const theme of ["light", "dark"]) for (const scale of ["sm", "md", "lg"]) for (const compact of [false, true]) {
    await appearance(page, theme, "indigo", scale, compact);
    for (const section of ["issues", "planning", "library"]) {
      const trigger = page.locator(`${tabs}[data-dock-menu-trigger="${section}"]`);
      await trigger.click();
      const selector = `[data-dock-menu="${section}"]`;
      await page.locator(selector).waitFor();
      await touchGeometry(page, selector);
      const box = (await page.locator(selector).boundingBox())!;
      const tab = (await trigger.boundingBox())!;
      assert.ok(box.x >= 0 && box.x + box.width <= viewport.width && box.y >= 0, `${section} menu stays on screen`);
      assert.ok(box.y + box.height <= tab.y + 1, `${section} menu sits above its tab`);
      if (screenshots) await page.screenshot({ path: resolve(directory, `mobile-menu-${section}-${theme}-${scale}-${compact ? "compact" : "comfortable"}.png`) });
      await page.keyboard.press("Escape");
      await page.locator(selector).waitFor({ state: "hidden" });
    }
  }
  await appearance(page, "light");
}
