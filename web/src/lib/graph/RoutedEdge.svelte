<script lang="ts" module>
  /** Context key: looks up an edge's current line by edge id. */
  export const ROUTES = Symbol("graph routes");
</script>

<script lang="ts">
  import { getContext } from "svelte";
  import { BaseEdge, type EdgeProps } from "@xyflow/svelte";
  import { routePath, type Route } from "./route";

  let { id, style, markerStart, markerEnd, interactionWidth }: EdgeProps = $props();

  const routeOf = getContext<(id: string) => Route | undefined>(ROUTES);
  let route = $derived(routeOf(id));
</script>

{#if route}
  <BaseEdge {id} path={routePath(route)} {style} {markerStart} {markerEnd} {interactionWidth} />
{/if}
