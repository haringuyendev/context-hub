// Fixture "test runner" for the bench: prints a long log in which exactly one test fails.
for (let i = 1; i <= 400; i++) {
  const name = `PrescriptionDoseTests.Case${String(i).padStart(3, "0")}`;
  if (i === 287) console.log(`FAIL ${name}_RoundsHalfTablet: expected 0.5 but was 0.4999 (HIS.Tests/PrescriptionDoseTests.cs:87)`);
  else console.log(`PASS ${name} (${(i % 9) + 1} ms)`);
}
console.log("399 passed, 1 failed");
process.exit(1);
