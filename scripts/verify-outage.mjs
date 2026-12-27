import assert from "node:assert/strict";
import { origin, token } from "./personal-test-client.mjs";

const phase = process.argv[2];
assert(["down", "up"].includes(phase));
const expected = phase === "down" ? 503 : 200;
for (const endpoint of ["/livez", "/config", "/readyz", "/api/catalog"]) {
  const request =
    endpoint === "/api/catalog"
      ? {
          method: "POST",
          headers: {
            Authorization: "Bearer " + token(),
            "Content-Type": "application/json",
          },
          body: "{}",
          signal: AbortSignal.timeout(35000),
        }
      : { signal: AbortSignal.timeout(4500) };
  const response = await fetch(origin + endpoint, request);
  const code = ["/livez", "/config"].includes(endpoint) ? 200 : expected;
  assert.equal(response.status, code, endpoint);
  console.log("Database", phase, endpoint, code);
}
