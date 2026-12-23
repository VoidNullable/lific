<script lang="ts">
  import { CalendarCheck, CalendarClock, CircleAlert, Hourglass } from "lucide-svelte";
  import type { IssueWait, WaitState } from "../api";

  let { wait, state, size = 13 }: { wait: IssueWait; state: WaitState; size?: number } = $props();
</script>

{#if state === "overdue"}
  <CircleAlert {size} />
{:else if wait.kind === "user"}
  <Hourglass {size} />
{:else if state === "due"}
  <CalendarCheck {size} />
{:else}
  <CalendarClock {size} />
{/if}
