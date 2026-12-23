import { plugin } from "bun";
import { iconModule } from "../src/lib/icons/build";
import { ICON_SHARDS } from "../src/lib/icons/shard";

const ids = ["virtual:icon-shards", "virtual:emoji", ...Array.from({ length: ICON_SHARDS }, (_, n) => `virtual:icons-${n}`)];
plugin({
  name: "lific-icon-data",
  setup(build) {
    for (const id of ids) build.module(id, () => ({ contents: iconModule(id)!, loader: "js" }));
  },
});
