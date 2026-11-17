// Run INSIDE sbx.sh: resolves names with the system resolver (getaddrinfo). A real, resolvable name must FAIL here,
// while "localhost" (answered from /etc/hosts) must still work. Prints the error code of each lookup.
// This is the only place the probes name a real host, and only as a lookup that is expected to be denied.
import { lookup } from "node:dns/promises";

for (const name of ["localhost", "example.com", "dns.google"]) {
  const t0 = Date.now();
  try {
    const r = await lookup(name, { all: true });
    console.log(`${name}: RESOLVED ${r.map((a) => a.address).join(",")} in ${Date.now() - t0}ms`);
  } catch (e) {
    console.log(`${name}: failed in ${Date.now() - t0}ms code=${(e as { code?: string }).code}`);
  }
}
