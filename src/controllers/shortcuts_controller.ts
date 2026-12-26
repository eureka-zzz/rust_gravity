import type { ApiClient } from "../ipc";
import type { AppState, RightPanelTab } from "../state";
import type { ModelMenuState } from "../ui/composer";
import { sortConversationsLatestFirst } from "../ui/sidebar";

export interface ShortcutsControllerDeps {
  root: HTMLElement;
  client: ApiClient;
  modelMenu: ModelMenuState;
  stoppedByUser: Record<string, boolean>;
  getState: () => AppState;
  setState: (next: AppState) => void;
  getMenus: () => { modeMenuOpen: boolean; contextMenuOpen: boolean; hasPopover: boolean };
  closeMenus: () => void;
  clearPopover: () => void;
  refreshModelMenuSlot: () => void;
  refreshComposerMenusOnly: () => void;
  refreshConvMoreMenuOnly: () => void;
  refreshPopoverSlot: () => void;
  refreshSettingsOnly: (resetScroll?: boolean) => void;
  refreshRightPanelOnly: () => void;
  refreshOverviewOnly: () => void;
  refreshSidebarOnly: () => void;
  refreshConversationSwitchSlots: (focusComposer?: boolean) => void;
  openRightPanel: (tab: RightPanelTab) => Promise<void>;
  selectConversation: (convId: string) => Promise<void>;
  createConversationForProject: (projectId: string | null) => Promise<string>;
  handleSendOrStop: () => Promise<void>;
}

export function createKeyDownHandler(
  deps: ShortcutsControllerDeps,
): (e: KeyboardEvent) => Promise<void> {
  const {
    root,
    client,
    modelMenu,
    stoppedByUser,
    getState,
    setState,
    getMenus,
    closeMenus,
    clearPopover,
    refreshModelMenuSlot,
    refreshComposerMenusOnly,
    refreshConvMoreMenuOnly,
    refreshPopoverSlot,
    refreshSettingsOnly,
    refreshRightPanelOnly,
    refreshOverviewOnly,
    refreshSidebarOnly,
    refreshConversationSwitchSlots,
    openRightPanel,
    selectConversation,
    createConversationForProject,
    handleSendOrStop,
  } = deps;

  return async function onKeyDown(e: KeyboardEvent): Promise<void> {
    try {
      const state = getState();
      if (e.key === "Escape") {
        if (modelMenu.open) {
          modelMenu.open = false;
          modelMenu.activeSubmenu = null;
          refreshModelMenuSlot();
          return;
        }
        const menus = getMenus();
        if (menus.modeMenuOpen || menus.contextMenuOpen) {
          closeMenus();
          refreshComposerMenusOnly();
          return;
        }
        if (state.convMenuOpen) {
          setState({ ...state, convMenuOpen: false });
          refreshConvMoreMenuOnly();
          return;
        }
        if (menus.hasPopover) {
          clearPopover();
          refreshPopoverSlot();
          return;
        }
        if (state.remoteQrModalOpen) {
          setState({ ...state, remoteQrModalOpen: false });
          refreshSettingsOnly();
          return;
        }
        if (state.settingsOpen) {
          setState({ ...state, settingsOpen: false });
          refreshSettingsOnly();
          return;
        }
      }

      if (
        (e.ctrlKey || e.metaKey) &&
        (e.shiftKey || e.altKey) &&
        e.key.toLowerCase() === "b"
      ) {
        e.preventDefault();
        if (state.diffDrawerOpen) {
          setState({ ...state, diffDrawerOpen: false });
          refreshRightPanelOnly();
        } else {
          await openRightPanel(state.rightPanelTab);
        }
        return;
      }

      if (e.altKey && e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        const cid = state.activeConversationId;
        if (cid) {
          const updated = await client.togglePinConversation(cid);
          const cur = getState();
          setState({
            ...cur,
            conversations: cur.conversations.map((c) =>
              c.local_id === cid ? updated : c,
            ),
          });
          refreshSidebarOnly();
        }
        return;
      }

      if (
        e.altKey &&
        !e.ctrlKey &&
        !e.metaKey &&
        (e.key === "ArrowUp" || e.key === "ArrowDown")
      ) {
        const ordered = sortConversationsLatestFirst(state.conversations);
        if (ordered.length > 1) {
          e.preventDefault();
          const idx = ordered.findIndex(
            (c) => c.local_id === state.activeConversationId,
          );
          const delta = e.key === "ArrowUp" ? -1 : 1;
          const nextIdx =
            idx < 0
              ? 0
              : (idx + delta + ordered.length) % ordered.length;
          await selectConversation(ordered[nextIdx].local_id);
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.altKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        setState({
          ...state,
          overviewOpen: !state.overviewOpen,
          diffDrawerOpen: false,
        });
        refreshRightPanelOnly();
        refreshOverviewOnly();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "b") {
        e.preventDefault();
        setState({ ...state, sidebarCollapsed: !state.sidebarCollapsed });
        refreshSidebarOnly();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        root.querySelector<HTMLInputElement>("#sidebar-search")?.focus();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "l") {
        e.preventDefault();
        root.querySelector<HTMLTextAreaElement>("#composer-input")?.focus();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key === "/") {
        e.preventDefault();
        root.querySelector<HTMLButtonElement>("#composer-model-trigger")?.click();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "d") {
        const cid = state.activeConversationId;
        if (cid && state.inFlightByConv[cid]) {
          e.preventDefault();
          stoppedByUser[cid] = true;
          await client.stopChatGeneration(cid);
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
        e.preventDefault();
        await createConversationForProject(state.activeProjectId);
        refreshConversationSwitchSlots(true);
        return;
      }

      if ((e.ctrlKey || e.metaKey) && (e.key === "," || e.key === "?")) {
        e.preventDefault();
        if (e.key === "?") {
          setState({ ...state, settingsOpen: true, settingsTab: "shortcuts" });
        } else {
          setState({ ...state, settingsOpen: !state.settingsOpen });
        }
        refreshSettingsOnly();
        return;
      }

      const active = document.activeElement;
      if (active && active.id === "settings-remote-device-name" && e.key === "Enter") {
        e.preventDefault();
        root
          .querySelector<HTMLButtonElement>("[data-action='save-remote-device-name']")
          ?.click();
        return;
      }
      if (active && active.id === "agy-login-code-input" && e.key === "Enter") {
        e.preventDefault();
        root
          .querySelector<HTMLButtonElement>("[data-action='submit-agy-login']")
          ?.click();
        return;
      }
      if (active && active.id === "composer-input" && e.key === "Enter") {
        const wantsCtrl = state.settings.send_key === "ctrl-enter";
        if (wantsCtrl && (e.ctrlKey || e.metaKey)) {
          e.preventDefault();
          await handleSendOrStop();
        } else if (!wantsCtrl && !e.shiftKey) {
          e.preventDefault();
          await handleSendOrStop();
        }
      }
    } catch {
      // handled safely
    }
  };
}
