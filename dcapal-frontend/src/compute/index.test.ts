import { beforeEach, describe, expect, it, vi } from "vitest";

const { spawnMock, workerCtorMock, terminateMock } = vi.hoisted(() => ({
  spawnMock: vi.fn(),
  workerCtorMock: vi.fn(),
  terminateMock: vi.fn(),
}));

vi.mock("threads", () => ({
  spawn: spawnMock,
  Thread: {
    terminate: terminateMock,
  },
  Worker: function Worker(url: URL, options: { name: string }) {
    workerCtorMock(url, options);
    return { url, options };
  },
}));

import { __resetComputeWorkersForTests, analyze, solve } from "./index";
import type { AdvancedInput, AdvancedResult } from "./types";

const input: AdvancedInput = {
  version: 1,
  budget: 1000,
  currency: "EUR",
  buyOnly: true,
  targets: { type: "absolute" },
  assets: [
    {
      id: { provider: "yahoo", symbol: "VWCE" },
      quantity: 0,
      price: 123,
      unit: "wholeOnly",
      targetWeight: 100,
    },
  ],
};

const result = (unallocatedCash: number): AdvancedResult => ({
  version: 1,
  status: "solved",
  currency: "EUR",
  errors: [],
  assets: [],
  totals: {
    projectedValue: 1000,
    allocatedBudget: 1000 - unallocatedCash,
    unallocatedCash,
    totalFees: 0,
    saleProceeds: 0,
    purchaseBudget: 1000,
  },
});

describe("compute boundary", () => {
  beforeEach(async () => {
    await __resetComputeWorkersForTests();
    vi.clearAllMocks();
    terminateMock.mockResolvedValue(undefined);
  });

  it("reuses analyzer worker across calls", async () => {
    const analyzerRpc = {
      analyzeAndSolve: vi
        .fn()
        .mockResolvedValueOnce(123.45)
        .mockResolvedValueOnce(678.9),
    };
    spawnMock.mockResolvedValue(analyzerRpc);

    const assets = {
      SPY: {
        symbol: "SPY",
        target_weight: 1,
        shares: 10,
        price: 500,
      },
    };

    const result1 = await analyze(assets);
    const result2 = await analyze(assets);

    expect(result1).toBe(123.45);
    expect(result2).toBe(678.9);
    expect(spawnMock).toHaveBeenCalledTimes(1);
    expect(workerCtorMock).toHaveBeenCalledTimes(1);
    expect(workerCtorMock.mock.calls[0][1]).toStrictEqual({
      name: "wasm-analyzer-worker",
    });
    expect(analyzerRpc.analyzeAndSolve).toHaveBeenCalledTimes(2);
    expect(analyzerRpc.analyzeAndSolve).toHaveBeenNthCalledWith(1, assets);
    expect(analyzerRpc.analyzeAndSolve).toHaveBeenNthCalledWith(2, assets);
    expect(terminateMock).not.toHaveBeenCalled();
  });

  it("serializes solve calls on the same worker", async () => {
    /*
     * GIVEN a solver worker whose first call is still pending
     * WHEN a second solve is requested
     * THEN it waits for the first one on the same worker and both resolve
     * with their own typed result
     */
    let releaseFirstCall: () => void = () => {};
    const firstCall = new Promise<void>((resolve) => {
      releaseFirstCall = resolve;
    });

    const solverRpc = {
      makeAndSolve: vi
        .fn()
        .mockImplementationOnce(async () => {
          await firstCall;
          return result(10);
        })
        .mockResolvedValueOnce(result(5)),
    };
    spawnMock.mockResolvedValue(solverRpc);

    const call1 = solve(input);
    const call2 = solve(input);

    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(spawnMock).toHaveBeenCalledTimes(1);
    expect(solverRpc.makeAndSolve).toHaveBeenCalledTimes(1);

    releaseFirstCall();

    await expect(call1).resolves.toStrictEqual(result(10));
    await expect(call2).resolves.toStrictEqual(result(5));

    expect(solverRpc.makeAndSolve).toHaveBeenCalledTimes(2);
    expect(solverRpc.makeAndSolve).toHaveBeenCalledWith(input);
    expect(terminateMock).not.toHaveBeenCalled();
  });

  it("returns null when the solver worker fails or returns a bad shape", async () => {
    /*
     * GIVEN a solver worker that throws, then one returning a legacy Map-shaped payload
     * WHEN solve runs twice
     * THEN each call resolves to null and the failing worker is terminated
     */
    const failingRpc = {
      makeAndSolve: vi.fn().mockRejectedValue(new Error("boom")),
    };
    const legacyRpc = {
      makeAndSolve: vi.fn().mockResolvedValue({ budget_left: 1 }),
    };
    spawnMock
      .mockResolvedValueOnce(failingRpc)
      .mockResolvedValueOnce(legacyRpc);
    vi.spyOn(console, "error").mockImplementation(() => {});

    await expect(solve(input)).resolves.toBeNull();
    await expect(solve(input)).resolves.toBeNull();
    expect(terminateMock).toHaveBeenCalledWith(failingRpc);
  });

  it("terminates failed analyzer worker and recreates it on next call", async () => {
    const failingRpc = {
      analyzeAndSolve: vi.fn().mockRejectedValue(new Error("boom")),
    };
    const healthyRpc = {
      analyzeAndSolve: vi.fn().mockResolvedValue(42),
    };
    spawnMock
      .mockResolvedValueOnce(failingRpc)
      .mockResolvedValueOnce(healthyRpc);
    vi.spyOn(console, "error").mockImplementation(() => {});

    const assets = { SPY: { symbol: "SPY" } };

    const firstResult = await analyze(assets);
    const secondResult = await analyze(assets);

    expect(firstResult).toBeNull();
    expect(secondResult).toBe(42);
    expect(console.error).toHaveBeenCalledWith(
      "Unexpected exception in dcapal-optimizer analyzer worker:",
      expect.any(Error)
    );
    expect(spawnMock).toHaveBeenCalledTimes(2);
    expect(terminateMock).toHaveBeenCalledTimes(1);
    expect(terminateMock).toHaveBeenCalledWith(failingRpc);
  });

  it("returns null and does not spawn workers for invalid payloads", async () => {
    const analyzeResult = await analyze(
      null as unknown as Record<string, never>
    );
    const solveResult = await solve({
      ...input,
      budget: "100" as unknown as number,
    });

    expect(analyzeResult).toBeNull();
    expect(solveResult).toBeNull();
    expect(spawnMock).not.toHaveBeenCalled();
  });
});
