import { renderSafeMarkdown } from "../markdown";
import {
  type AppState,
  applyStreamEventToTranscript,
  onTurnFinishedDequeue,
} from "../state";
import type { StreamBatcher } from "../stream_batcher";
import type { FrontendStreamEvent } from "../types";
import { formatToolStepBody, stepDomKey } from "../ui/chat";
import { triggerAgentNotification } from "../ui/theme_audio";

export interface StreamControllerDeps {
  root: HTMLElement;
  batcher: StreamBatcher;
  stoppedByUser: Record<string, boolean>;
  getState: () => AppState;
  setState: (next: AppState) => void;
  refreshSidebarOnly: () => void;
  refreshChatAreaOnly: () => void;
  refreshComposerMenusOnly: () => void;
  refreshOverviewOnly: () => void;
  refreshRightPanelOnly: () => void;
  refreshUsageInBackground: () => Promise<void>;
  loadConversationOverview: (convId: string | null) => Promise<void>;
  loadGitDiff: () => Promise<void>;
  dispatchPromptToBackend: (convId: string, promptText: string) => Promise<void>;
}

export function createStreamEventHandler(
  deps: StreamControllerDeps,
): (ev: FrontendStreamEvent) => void {
  const {
    root,
    batcher,
    stoppedByUser,
    getState,
    setState,
    refreshSidebarOnly,
    refreshChatAreaOnly,
    refreshComposerMenusOnly,
    refreshOverviewOnly,
    refreshRightPanelOnly,
    refreshUsageInBackground,
    loadConversationOverview,
    loadGitDiff,
    dispatchPromptToBackend,
  } = deps;

  function updateStepStatusBadgeDom(domKey: string, status: string): void {
    const badges = root.querySelectorAll<HTMLElement>(
      `[data-step-status-key="${domKey}"]`,
    );
    const label = status === "active" ? "active" : status;
    badges.forEach((badge) => {
      badge.textContent =
        badge.closest("#diff-drawer-slot") && status === "active"
          ? "running"
          : label;
      badge.classList.toggle("is-active", status === "active");
      badge.classList.toggle("is-error", status === "error");
    });
  }

  return function handleStreamEvent(ev: FrontendStreamEvent): void {
    const state = getState();

    if (ev.type === "conversation_updated") {
      setState({
        ...state,
        conversations: state.conversations.map((c) =>
          c.local_id === ev.conversation.local_id ? ev.conversation : c,
        ),
      });
      refreshSidebarOnly();
      if (state.activeConversationId === ev.conversation.local_id) {
        refreshChatAreaOnly();
      }
      return;
    }

    const convId = ev.local_id;
    const current = state.transcripts[convId] || {
      local_id: convId,
      turns: [],
    };

    if (ev.type === "turn_started") {
      const turns = [...current.turns];
      const hasTurn = turns.some((t) => t.turn_id === ev.turn_id);
      if (!hasTurn) {
        const pendingIdx = turns.findIndex((t) =>
          t.turn_id.startsWith("pending-"),
        );
        if (pendingIdx >= 0) {
          turns[pendingIdx] = { ...turns[pendingIdx], turn_id: ev.turn_id };
        } else {
          turns.push({
            turn_id: ev.turn_id,
            user_text: "(Continued turn)",
            created_at_ms: Date.now(),
            steps: [],
            usage: null,
            denied_actions: [],
          });
        }
      }
      setState({
        ...state,
        inFlightByConv: { ...state.inFlightByConv, [convId]: true },
        transcripts: {
          ...state.transcripts,
          [convId]: { local_id: convId, turns },
        },
      });
      if (convId === state.activeConversationId) {
        refreshChatAreaOnly();
        refreshComposerMenusOnly();
      }
      return;
    }

    if (ev.type === "session_bound") {
      setState({
        ...state,
        conversations: state.conversations.map((c) =>
          c.local_id === convId
            ? { ...c, agy_conversation_id: ev.agy_conversation_id }
            : c,
        ),
      });
      return;
    }

    if (ev.type === "step_delta") {
      const domKey = stepDomKey(ev.turn_id, ev.step.step_index, ev.step.kind);
      const existingNode =
        convId === state.activeConversationId
          ? root.querySelector<HTMLElement>(`[data-step-key="${domKey}"]`)
          : null;

      setState({
        ...state,
        transcripts: {
          ...state.transcripts,
          [convId]: applyStreamEventToTranscript(current, ev),
        },
      });

      if (convId !== state.activeConversationId) {
        return;
      }

      if (existingNode && ev.step.kind === "agent-response") {
        const targetText = ev.step.text;
        batcher.enqueue(domKey, targetText, (latestText) => {
          const liveNode = root.querySelector<HTMLElement>(
            `[data-step-key="${domKey}"]`,
          );
          if (liveNode) {
            liveNode.innerHTML = renderSafeMarkdown(latestText);
          }
          const scroller = root.querySelector<HTMLElement>(
            "#chat-scroll-container",
          );
          if (
            scroller &&
            scroller.scrollHeight -
              scroller.scrollTop -
              scroller.clientHeight <=
              64
          ) {
            scroller.scrollTop = scroller.scrollHeight;
          }
        });
      } else if (existingNode && ev.step.kind === "thinking") {
        updateStepStatusBadgeDom(domKey, ev.step.status);
        const targetText = ev.step.text;
        batcher.enqueue(domKey, targetText, (latestText) => {
          const liveNode = root.querySelector<HTMLElement>(
            `[data-step-key="${domKey}"]`,
          );
          if (liveNode) {
            liveNode.textContent = latestText;
          }
        });
      } else if (
        existingNode &&
        (ev.step.kind === "tool" || ev.step.kind === "permission-denied")
      ) {
        updateStepStatusBadgeDom(domKey, ev.step.status);
        const targetText = formatToolStepBody(ev.step);
        const liveOutputText =
          [
            ev.step.tool_output || "",
            ev.step.error_message ? `Error: ${ev.step.error_message}` : "",
          ]
            .filter(Boolean)
            .join("\n\n") ||
          (ev.step.status === "active"
            ? "Command is running..."
            : "(No command stdout/stderr recorded)");
        batcher.enqueue(domKey, targetText, (latestText) => {
          const liveNode = root.querySelector<HTMLElement>(
            `[data-step-key="${domKey}"]`,
          );
          if (liveNode) {
            liveNode.textContent = latestText;
          }
          const rightTerm = root.querySelector<HTMLElement>(
            `#right-panel-task-output[data-active-task-step-key="${domKey}"]`,
          );
          if (rightTerm) {
            rightTerm.textContent = liveOutputText;
          }
        });
        const cur = getState();
        if (cur.overviewOpen && !cur.diffDrawerOpen) {
          refreshOverviewOnly();
        }
      } else {
        refreshChatAreaOnly();
        const cur = getState();
        if (
          cur.diffDrawerOpen &&
          cur.rightPanelTab === "tasks" &&
          (ev.step.kind === "tool" || ev.step.kind === "permission-denied")
        ) {
          refreshRightPanelOnly();
        }
      }
      return;
    }

    if (ev.type === "turn_finished") {
      batcher.flushNow();
      const updatedTranscript = applyStreamEventToTranscript(current, ev);
      const latestTurnId =
        updatedTranscript.turns[updatedTranscript.turns.length - 1]?.turn_id;

      let nextState: AppState = {
        ...state,
        transcripts: {
          ...state.transcripts,
          [convId]: updatedTranscript,
        },
        lastErrorByConv: {
          ...state.lastErrorByConv,
          [convId]: ev.status === "ERROR" ? ev.error || "Turn failed" : null,
        },
      };
      setState(nextState);

      // If a newer turn already replaced this one (e.g. Immediate mode), do not clear inFlight
      if (latestTurnId && latestTurnId !== ev.turn_id) {
        refreshChatAreaOnly();
        refreshComposerMenusOnly();
        return;
      }

      const wasUserStopped = Boolean(stoppedByUser[convId]);
      stoppedByUser[convId] = false;

      if (ev.status === "SUCCESS" && !wasUserStopped) {
        const dq = onTurnFinishedDequeue(nextState, convId);
        nextState = dq.nextState;
        setState(nextState);
        refreshChatAreaOnly();
        refreshComposerMenusOnly();
        void refreshUsageInBackground();
        triggerAgentNotification(
          nextState.settings,
          "RustGravity",
          ev.denied_actions.length > 0
            ? `Action requires approval (${ev.denied_actions.join(", ")})`
            : "Agent turn completed",
        );
        if (nextState.overviewOpen || nextState.diffDrawerOpen) {
          void loadConversationOverview(convId);
        }
        if (
          nextState.diffDrawerOpen &&
          nextState.rightPanelTab === "review" &&
          convId === nextState.activeConversationId
        ) {
          void loadGitDiff().then(() => refreshRightPanelOnly());
        } else if (
          nextState.diffDrawerOpen &&
          nextState.rightPanelTab === "tasks" &&
          convId === nextState.activeConversationId
        ) {
          refreshRightPanelOnly();
        }
        if (dq.dispatchNext) {
          void dispatchPromptToBackend(convId, dq.dispatchNext);
        }
      } else {
        nextState = {
          ...nextState,
          inFlightByConv: { ...nextState.inFlightByConv, [convId]: false },
        };
        setState(nextState);
        refreshChatAreaOnly();
        refreshComposerMenusOnly();
        if (ev.status === "ERROR") {
          triggerAgentNotification(
            nextState.settings,
            "RustGravity",
            ev.error || "Agent turn failed",
          );
        }
        if (
          nextState.diffDrawerOpen &&
          nextState.rightPanelTab === "tasks" &&
          convId === nextState.activeConversationId
        ) {
          refreshRightPanelOnly();
        }
      }
    }
  };
}
