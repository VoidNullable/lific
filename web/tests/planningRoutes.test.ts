import { describe, expect, test } from "bun:test";
import {
  checkFromQuery,
  checkLabel,
  featureRoute,
  milestoneRoute,
  parsePlanningIdentifier,
  recordRoute,
  routeIdentifier,
} from "../src/lib/planning/shared/routes";
import { routePageTitle } from "../src/lib/pageTitle";
import { splitResourcePath } from "../src/lib/commentLinks";
import { SIGNED_OUT_PAGES } from "../src/lib/signedOut";

describe("planning links", () => {
  test("detail links carry the full identifier, like Issues", () => {
    expect(featureRoute("PAY", "PAY-FEAT-3")).toBe("/PAY/features/PAY-FEAT-3");
    expect(milestoneRoute("PAY", "PAY-MS-1")).toBe("/PAY/milestones/PAY-MS-1");
    expect(recordRoute("PAY", "milestone", "PAY-MS-2")).toBe("/PAY/milestones/PAY-MS-2");
  });

  test("a check opens inside its milestone through ?check", () => {
    expect(milestoneRoute("PAY", "PAY-MS-1", 2)).toBe("/PAY/milestones/PAY-MS-1?check=2");
    expect(checkLabel({ number: 2 })).toBe("C2");
    expect(checkFromQuery(new URLSearchParams("check=2"))).toBe(2);
    expect(checkFromQuery(new URLSearchParams("check=C3"))).toBe(3);
    expect(checkFromQuery(new URLSearchParams("check=0"))).toBeNull();
    expect(checkFromQuery(new URLSearchParams("check=x"))).toBeNull();
    expect(checkFromQuery(new URLSearchParams(""))).toBeNull();
  });

  test("identifiers parse by kind, and an Issue or a Feature check never does", () => {
    expect(parsePlanningIdentifier("PAY-FEAT-3")).toEqual({ project: "PAY", kind: "feature", sequence: 3 });
    expect(parsePlanningIdentifier("pay-ms-12")).toEqual({ project: "PAY", kind: "milestone", sequence: 12 });
    expect(parsePlanningIdentifier("PAY-MS-1-C2")).toEqual({ project: "PAY", kind: "milestone", sequence: 1, check: 2 });
    expect(parsePlanningIdentifier("PAY-3")).toBeNull();
    expect(parsePlanningIdentifier("PAY-FEAT-1-C1")).toBeNull();
    expect(parsePlanningIdentifier("PAY-PLAN-2")).toBeNull();
  });

  test("a route segment names a record of its own kind and project, or nothing", () => {
    expect(routeIdentifier("pay", "milestone", "1")).toBe("PAY-MS-1");
    expect(routeIdentifier("PAY", "milestone", "pay-ms-4")).toBe("PAY-MS-4");
    expect(routeIdentifier("PAY", "feature", "PAY-FEAT-2")).toBe("PAY-FEAT-2");
    expect(routeIdentifier("PAY", "feature", "PAY-MS-2")).toBeNull();
    expect(routeIdentifier("PAY", "milestone", "SOLO-MS-1")).toBeNull();
    expect(routeIdentifier("PAY", "milestone", "PAY-MS-1-C1")).toBeNull();
    expect(routeIdentifier("PAY", "feature", "0")).toBeNull();
    expect(routeIdentifier("PAY", "feature", "new")).toBeNull();
  });

  test("tab titles, path-style deep links and published-project reads", () => {
    expect(routePageTitle({ type: "app", page: "features", project: "PAY" })).toBe("Features · PAY · Lific");
    expect(routePageTitle({ type: "app", page: "milestones", project: "PAY" })).toBe("Milestones · PAY · Lific");
    expect(routePageTitle({ type: "app", page: "milestone-detail", project: "PAY", identifier: "PAY-MS-1" }))
      .toBe("PAY-MS-1 · PAY · Lific");
    expect(splitResourcePath("/lific/PAY/milestones/PAY-MS-1")).toEqual({
      basePath: "/lific",
      route: "/PAY/milestones/PAY-MS-1",
    });
    expect(splitResourcePath("/PAY/features/PAY-FEAT-2")?.route).toBe("/PAY/features/PAY-FEAT-2");
    for (const page of ["features", "feature-detail", "milestones", "milestone-detail"]) {
      expect(SIGNED_OUT_PAGES.has(page)).toBe(true);
    }
  });
});
