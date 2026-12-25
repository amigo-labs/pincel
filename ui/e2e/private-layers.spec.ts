import { expect, test, type Locator, type Page } from '@playwright/test';
import { createDocument, solidPng } from './helpers';
import { commandCalls, reply } from './tauri-mock';
import { chatCall, sendMessage, sent, startDesktop, undoButton, type Mode } from './assistant-helpers';

// Private layers (docs/specs/agent-private-layers.md): the switch in the
// Layers panel, and what the Assistant's tools and `gen.image` get of a
// layer that carries the mark. The rules of each tool are tested in
// crates/pincel-agent/src/tests/private.rs.

const CHAT = 'chat-1-1';
const HINT = 'Agents never see this layer';

function rows(page: Page): Locator {
  return page.getByRole('list', { name: 'Layer list' }).getByRole('listitem');
}

function privateIcons(page: Page): Locator {
  return rows(page).getByRole('img', { name: HINT });
}

function privateSwitch(page: Page): Locator {
  return page
    .getByRole('group', { name: 'Layer properties' })
    .getByRole('checkbox', { name: 'Private for AI' });
}

/** Selects the row at `index` (top-most first). */
async function select(page: Page, index: number): Promise<void> {
  await rows(page).nth(index).locator('button[aria-pressed].text-left').click();
}

async function layerList(page: Page): Promise<Record<string, unknown>[]> {
  const list = await chatCall(page, CHAT, 'layer.list');
  expect(list.ok, list.error).toBe(true);
  return list.json?.layers as Record<string, unknown>[];
}

for (const mode of ['pixel', 'image'] as Mode[]) {
  test(`AC-01 ${mode}: the switch marks the layer as one undo step and shows the icon`, async ({
    page,
  }) => {
    await startDesktop(page, mode);
    await select(page, 0);
    await expect(privateSwitch(page)).not.toBeChecked();
    await expect(privateIcons(page)).toHaveCount(0);
    await privateSwitch(page).click();
    await expect(privateSwitch(page)).toBeChecked();
    await expect(privateIcons(page)).toHaveCount(1);
    await undoButton(page).click();
    await expect(privateSwitch(page)).not.toBeChecked();
    await expect(privateIcons(page)).toHaveCount(0);
    await expect(undoButton(page)).toBeDisabled();
    // Off again by hand is a step too.
    await privateSwitch(page).click();
    await privateSwitch(page).click();
    await expect(privateSwitch(page)).not.toBeChecked();
    await undoButton(page).click();
    await expect(privateSwitch(page)).toBeChecked();
  });

  test(`AC-02 ${mode}: a layer in a private group is private and its switch is disabled`, async ({
    page,
  }) => {
    await startDesktop(page, mode);
    await page.getByRole('button', { name: 'Add group' }).click();
    await expect(rows(page)).toHaveCount(2);
    // The new group is on top; the layer below moves into it.
    await rows(page).nth(1).getByRole('button', { name: /^Drag to reorder / }).press('Alt+ArrowRight');
    await expect(rows(page).nth(1)).toHaveAttribute('data-depth', '1');
    await select(page, 0);
    await privateSwitch(page).click();
    await expect(privateIcons(page)).toHaveCount(2);
    await select(page, 1);
    await expect(privateSwitch(page)).toBeChecked();
    await expect(privateSwitch(page)).toBeDisabled();
    expect((await layerList(page)).map((l) => l.private)).toEqual([true, true]);
  });

  test(`AC-02 ${mode}: a layer marked before its group is locked in by the group too`, async ({
    page,
  }) => {
    await startDesktop(page, mode);
    await page.getByRole('button', { name: 'Add group' }).click();
    await rows(page).nth(1).getByRole('button', { name: /^Drag to reorder / }).press('Alt+ArrowRight');
    await expect(rows(page).nth(1)).toHaveAttribute('data-depth', '1');
    // The layer first, then the group around it.
    await select(page, 1);
    await privateSwitch(page).click();
    await select(page, 0);
    await privateSwitch(page).click();
    await select(page, 1);
    await expect(privateSwitch(page)).toBeChecked();
    await expect(privateSwitch(page)).toBeDisabled();
    // The group unmarked: the layer keeps its own mark and its switch.
    await select(page, 0);
    await privateSwitch(page).click();
    await select(page, 1);
    await expect(privateSwitch(page)).toBeChecked();
    await expect(privateSwitch(page)).toBeEnabled();
  });

  test(`AC-05 AC-06 AC-08 ${mode}: the Assistant gets neither the name nor the pixels`, async ({
    page,
  }) => {
    await startDesktop(page, mode);
    const name = String((await layerList(page))[0]?.name);
    await select(page, 0);
    await privateSwitch(page).click();
    await expect(privateIcons(page)).toHaveCount(1);
    await sendMessage(page, 'What is in the picture?');
    const context = JSON.stringify(await sent(page));
    expect(context).toContain('Private layer');
    expect(context).not.toContain(name);
    expect(await layerList(page)).toEqual([
      expect.objectContaining({ name: 'Private layer', private: true }),
    ]);
    const region = { x: 0, y: 0, width: 4, height: 4 };
    const seen = await chatCall(page, CHAT, 'doc.read_pixels', { region });
    expect(seen.json).toMatchObject({ private_layers_omitted: 1 });
    const direct = await chatCall(page, CHAT, 'doc.read_pixels', { region, layer: 0 });
    expect(direct.ok).toBe(false);
    expect(direct.error).toContain('layer 0 is private');
  });

  test(`AC-12 ${mode}: gen.image sends nothing while the active layer is private`, async ({
    page,
  }) => {
    await startDesktop(page, mode);
    await reply(page, 'comfyui_generation_models', {
      checkpoints: [{ name: 'v1-5-pruned-emaonly-fp16.safetensors', family: 'sd15' }],
      loras: [],
    });
    await reply(page, 'comfyui_generate', { job: 5, seed: 42 });
    await reply(page, 'comfyui_variant', [...(await solidPng(page, 64, 64, '#0000ff'))]);
    await page.getByRole('button', { name: 'Add group' }).click();
    await rows(page).nth(1).getByRole('button', { name: /^Drag to reorder / }).press('Alt+ArrowRight');
    await select(page, 1);
    await privateSwitch(page).click();
    // The private layer itself, then the group around it.
    for (const active of [1, 0]) {
      await select(page, active);
      const made = await chatCall(page, CHAT, 'gen.image', { prompt: 'a pear', strength: 0.5 });
      expect(made.ok).toBe(false);
      expect(made.error).toContain('private');
    }
    expect(await commandCalls(page, 'comfyui_generate')).toHaveLength(0);
  });
}

test('the web app, which no agent reaches, does not offer the switch', async ({ page }) => {
  await createDocument(page, 'image', { width: 16, height: 16 });
  await expect(page.getByRole('group', { name: 'Layer properties' })).toBeVisible();
  await expect(privateSwitch(page)).toHaveCount(0);
});
