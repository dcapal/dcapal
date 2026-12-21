import { Solver } from "dcapal-optimizer-wasm";
import { expose } from "threads/worker";

expose({
  /**
   * Solves a typed advanced problem. Domain errors come back inside the result
   * (`status: "invalidInput"`); only shape mismatches and runtime failures
   * throw. The problem handle is always released.
   */
  async makeAndSolve(input) {
    const handle = Solver.build_problem({ ...input, type: "advanced" });
    try {
      return Solver.solve(handle);
    } finally {
      try {
        if (!Solver.delete_problem(handle)) {
          console.error(`Failed to delete solved problem (handle=${handle})`);
        }
      } catch (error) {
        console.error(`Failed to delete problem (handle=${handle})`, error);
      }
    }
  },
});
