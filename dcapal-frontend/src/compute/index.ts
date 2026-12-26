import { spawn, Thread, Worker } from "threads";
import {
  type AdvancedInput,
  type AdvancedResult,
  type AnalyzeRequest,
  type AnalyzeSolution,
  isAdvancedInput,
  isAdvancedResult,
  isAnalyzeRequest,
} from "./types";

interface AnalyzerWorkerRpc {
  analyzeAndSolve(assets: AnalyzeRequest): Promise<AnalyzeSolution>;
}

interface SolverWorkerRpc {
  makeAndSolve(input: AdvancedInput): Promise<unknown>;
}

type WorkerRpc = AnalyzerWorkerRpc | SolverWorkerRpc;

interface WorkerState<TWorker extends WorkerRpc> {
  instancePromise: Promise<TWorker> | null;
  queueTail: Promise<unknown>;
}

const createWorkerState = <
  TWorker extends WorkerRpc,
>(): WorkerState<TWorker> => ({
  instancePromise: null,
  queueTail: Promise.resolve(),
});

const analyzerState = createWorkerState<AnalyzerWorkerRpc>();
const solverState = createWorkerState<SolverWorkerRpc>();

const createAnalyzerWorker = (): unknown =>
  new Worker(
    new URL(
      "./workers/analyzer.worker.js",
      import.meta.url
    ) as unknown as string,
    { name: "wasm-analyzer-worker" }
  );

const createSolverWorker = (): unknown =>
  new Worker(
    new URL("./workers/solver.worker.js", import.meta.url) as unknown as string,
    { name: "wasm-solver-worker" }
  );

const enqueueSerialized = async <TWorker extends WorkerRpc, TResult>(
  state: WorkerState<TWorker>,
  task: () => Promise<TResult>
): Promise<TResult> => {
  const run = (): Promise<TResult> => task();
  state.queueTail = state.queueTail.then(run, run);
  return state.queueTail as Promise<TResult>;
};

const getWorker = async <TWorker extends WorkerRpc>(
  state: WorkerState<TWorker>,
  createWorker: () => unknown
): Promise<TWorker> => {
  if (state.instancePromise) return state.instancePromise;

  state.instancePromise = (
    spawn(
      createWorker() as Parameters<typeof spawn>[0]
    ) as unknown as Promise<TWorker>
  ).catch((error: unknown) => {
    state.instancePromise = null;
    throw error;
  });

  return state.instancePromise;
};

const terminateWorkerPromise = async <TWorker extends WorkerRpc>(
  workerPromise: Promise<TWorker> | null
): Promise<void> => {
  if (!workerPromise) return;

  try {
    const worker = await workerPromise;
    // TODO(migrate): narrow spawned thread proxy type from threads to avoid this cast.
    await Thread.terminate(
      worker as unknown as Parameters<typeof Thread.terminate>[0]
    );
  } catch {
    // no-op: if worker failed to spawn/terminate there's nothing else to do
  }
};

const runWithWorker = async <TWorker extends WorkerRpc, TResult>(
  state: WorkerState<TWorker>,
  createWorker: () => unknown,
  operation: (worker: TWorker) => Promise<TResult>
): Promise<TResult> => {
  return enqueueSerialized(state, async () => {
    const workerPromise = getWorker(state, createWorker);

    try {
      const worker = await workerPromise;
      return await operation(worker);
    } catch (error) {
      state.instancePromise = null;
      await terminateWorkerPromise(workerPromise);
      throw error;
    }
  });
};

export const analyze = async (
  assets: AnalyzeRequest
): Promise<AnalyzeSolution> => {
  if (!isAnalyzeRequest(assets)) return null;

  try {
    return await runWithWorker(
      analyzerState,
      createAnalyzerWorker,
      async (worker) => worker.analyzeAndSolve(assets)
    );
  } catch (error) {
    console.error(
      "Unexpected exception in dcapal-optimizer analyzer worker:",
      error
    );
    return null;
  }
};

/**
 * Runs the advanced allocation optimizer. Resolves to the typed result (whose
 * `status` may be `invalidInput` for domain errors), or null when the request
 * is malformed, the worker fails, or the worker returns an unexpected shape.
 */
export const solve = async (
  input: AdvancedInput
): Promise<AdvancedResult | null> => {
  if (!isAdvancedInput(input)) return null;

  try {
    const result = await runWithWorker(
      solverState,
      createSolverWorker,
      async (worker) => worker.makeAndSolve(input)
    );
    if (!isAdvancedResult(result)) {
      console.error("Unexpected result shape from dcapal-optimizer:", result);
      return null;
    }
    return result;
  } catch (error) {
    console.error(
      "Unexpected exception in dcapal-optimizer solver worker:",
      error
    );
    return null;
  }
};

export const __resetComputeWorkersForTests = async (): Promise<void> => {
  const analyzerPromise = analyzerState.instancePromise;
  const solverPromise = solverState.instancePromise;

  analyzerState.instancePromise = null;
  solverState.instancePromise = null;
  analyzerState.queueTail = Promise.resolve();
  solverState.queueTail = Promise.resolve();

  await Promise.all([
    terminateWorkerPromise(analyzerPromise),
    terminateWorkerPromise(solverPromise),
  ]);
};
