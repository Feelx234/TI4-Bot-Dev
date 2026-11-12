import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import type { LobbyDto } from "../../../src/protocol/types";
import { openMapLobby } from "../_shared/mapLobby";
import { GAME_ID } from "../_shared/mockGame";
import { shot } from "../_shared/shot";

// The lobby's bot picker with the two MCTS kinds (the server lists them in `bot_kinds`). The server
// is mocked, the Lobby component is not.
/** The printed cards the page asks the server for. */
const catalog = (page: Page) =>
  page.route("**/api/catalog", (route) =>
    route.fulfill({ path: join(process.cwd(), "..", "fixtures", "catalog", "catalog.json"), contentType: "application/json" }),
  );

const KINDS = ["random", "smart", "mcts-fast", "mcts-strong"];

const withKinds = (lobby: LobbyDto): LobbyDto => ({ ...lobby, bot_kinds: KINDS });

const withBotSeats = (lobby: LobbyDto): LobbyDto => ({
  ...lobby,
  bot_kinds: KINDS,
  slots: lobby.slots.map((slot, index) =>
    index === 1 || index === 2
      ? { ...slot, occupant: `bot_${index}`, nickname: index === 1 ? "Rule bot 1" : "MCTS strong 1", bot: index === 1 ? "smart" : "mcts-strong", connected: true }
      : index === 3
        ? { ...slot, occupant: "bot_3", nickname: "MCTS fast 1", bot: "mcts-fast", connected: true }
        : slot,
  ),
});

for (const size of [{ name: "desktop", width: 1100, height: 900 }, { name: "390x844", width: 390, height: 844 }]) {
  test(`picker offers the MCTS kinds ${size.name}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: size.width, height: size.height });
    await catalog(page);
    await openMapLobby(page, { players: 4, alias: "4pLearnToPlayPoK", patchLobby: withKinds });
    const select = page.getByTestId("new-bot-kind");
    await expect(select).toBeVisible();
    await expect(select.locator("option")).toHaveText(["Rule bot", "MCTS fast (64 simulations)", "MCTS strong (256 simulations)"]);
    await expect(page.getByTestId("mcts-bot-hint")).toHaveCount(0);
    await shot(page, testInfo, `1-picker-default-${size.name}`);
    await select.selectOption("mcts-strong");
    await expect(page.getByTestId("mcts-bot-hint")).toContainText("Learn to Play map");
    await shot(page, testInfo, `2-picker-strong-${size.name}`);
  });

  test(`seated bots show their kind ${size.name}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: size.width, height: size.height });
    await catalog(page);
    await openMapLobby(page, { players: 5, alias: "5pStandard", patchLobby: withBotSeats });
    await expect(page.getByTestId("bot-badge-2")).toHaveText("Rule bot");
    await expect(page.getByTestId("bot-badge-3")).toHaveText("MCTS strong");
    await expect(page.getByTestId("bot-badge-4")).toHaveText("MCTS fast");
    await shot(page, testInfo, `3-seated-${size.name}`);
  });
}

test("a table outside the training is refused with the reason", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1100, height: 900 });
  const reason =
    "The MCTS bots only play the table they were trained on: four players (this table has 6). Use the Rule bot instead.";
  await catalog(page);
  await openMapLobby(page, { players: 6, patchLobby: withKinds });
  await page.route(`**/api/games/${GAME_ID}/lobby/bots`, (route) => route.fulfill({ status: 400, contentType: "text/plain", body: reason }));
  await page.getByTestId("new-bot-kind").selectOption("mcts-fast");
  const sent = page.waitForRequest((r) => r.url().endsWith("/lobby/bots"));
  await page.getByTestId("add-smart-bot-button").click();
  expect((await sent).postDataJSON()).toMatchObject({ kind: "mcts-fast", count: 1 });
  await expect(page.getByText(reason)).toBeVisible();
  await shot(page, testInfo, "4-refused-six-players");
});
