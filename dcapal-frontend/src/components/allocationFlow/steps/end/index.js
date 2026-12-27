import React, { useEffect, useState } from "react";
import { Step, useAppStore } from "@/state/appStore";
import { replacer, roundAmount, timeout } from "@utils/index.js";
import { Spinner } from "@components/spinner/spinner";
import { toast } from "react-hot-toast";
import { useCurrentPortfolio, usePortfolioStore } from "@/state/portfolioStore";
import { AllocateCard } from "./allocateCard";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { solve as runSolver } from "@/compute";
import { buildAdvancedInput } from "@/compute/advancedInput";
import { buildCards, tradedCards } from "./allocationView";

export const EndStep = ({ useTaxEfficient, useAllBudget, useWholeShares }) => {
  const [solution, setSolution] = useState(null);
  const [isLoading, setIsLoading] = useState(true);
  const [isUpdated, setIsUpdated] = useState(false);
  const setAllocationFlowStep = useAppStore(
    (state) => state.setAllocationFlowStep
  );

  const { t } = useTranslation();
  const pfolio = useCurrentPortfolio();
  const setQty = usePortfolioStore((state) => state.setQty);
  const clearBudget = usePortfolioStore((state) => state.clearBudget);
  const budget = pfolio?.budget || 0;
  const assets = pfolio?.assets || {};
  const quoteCcy = pfolio?.quoteCcy || "";
  const fees = pfolio?.fees || null;

  const hasRecommendation = !!solution && solution.status !== "invalidInput";
  // Blocking input problems, which the error screen lists one by one
  const errors = solution?.errors || [];
  const cards = hasRecommendation ? buildCards(assets, solution, quoteCcy) : [];

  useEffect(() => {
    const loadSolution = async () => {
      // The "tax efficient" toggle means buy-only: never sell. Otherwise
      // every over-allocated asset is sold (a drift band of 0) until the user
      // can choose a band.
      const input = buildAdvancedInput({
        budget,
        currency: quoteCcy,
        assets,
        fees,
        buyOnly: useTaxEfficient,
        driftBand: useTaxEfficient ? undefined : 0,
        useAllBudget,
        useWholeShares,
      });

      console.debug(`input=${JSON.stringify(input)}`);

      const [sol] = await Promise.all([runSolver(input), timeout(1000)]);
      console.debug(`solution=${JSON.stringify(sol, replacer)}`);
      if (sol?.status === "invalidInput") {
        console.error(
          `Optimizer rejected the input: ${JSON.stringify(sol.errors)}`
        );
      }
      setIsLoading(false);
      if (sol) {
        setSolution(sol);
      }
    };

    loadSolution();
  }, []);

  const onClickUpdate = () => {
    // Prevent multiple updates
    if (isUpdated) {
      toast.success(t("endStep.portfolioAlreadyUpdated"), {
        position: "top-right",
        duration: 2000,
      });
      return;
    }

    // Buys and sells alike: the portfolio takes the proposed quantities
    const updatedAssets = tradedCards(cards);

    if (updatedAssets.length > 0) {
      updatedAssets.forEach((card) => {
        setQty({
          symbol: card.symbol,
          qty: card.updatedQty,
        });
      });

      // Set updated state
      setIsUpdated(true);

      // Success toast
      toast.success(
        `${t("endStep.portfolioUpdated")}: ${updatedAssets.length} ${t("endStep.assetsUpdated")}`,
        {
          position: "top-right",
          duration: 3000,
        }
      );
    } else {
      // No changes toast
      toast.success(t("endStep.noAssetsToUpdate"), {
        position: "top-right",
        duration: 2000,
      });
    }

    clearBudget();
    setAllocationFlowStep({ step: Step.PORTFOLIO });
  };

  const onClickGoBack = () => {
    clearBudget();
    setAllocationFlowStep({ step: Step.PORTFOLIO });
  };

  return (
    <div className="w-full flex flex-col items-center">
      {isLoading && (
        <>
          <div className="mt-2 mb-8 text-3xl font-light">
            {t("endStep.budgetAllocated")}
          </div>
          <Spinner />
        </>
      )}
      {!isLoading && hasRecommendation && (
        <>
          <div className="mt-2 mb-8 text-3xl font-light">
            <span className="text-4xl">📊</span> {t("endStep.allocationReady")}
          </div>
          {solution.status === "noOp" && (
            <p className="mb-4 text-center font-light" role="status">
              {solution.noOpReason === "onTarget"
                ? t("endStep.noOpNotice")
                : t("endStep.noTradeNotice")}
            </p>
          )}
          {solution.status === "partial" && (
            <p className="mb-4 text-center font-light" role="status">
              {t("endStep.partialNotice")}
            </p>
          )}
          <div className="w-full flex flex-col items-center">
            {cards.map((c) => (
              <AllocateCard
                key={c.symbol}
                symbol={c.symbol}
                name={c.name}
                aclass={c.aclass}
                qty={c.qty}
                price={c.price}
                amount={roundAmount(c.amount)}
                oldAmount={roundAmount(c.oldAmount)}
                weight={c.weight}
                oldWeight={c.oldWeight}
                targetWeight={c.targetWeight}
                tradeQty={c.tradeQty}
                fee={c.fee}
                feeImpact={c.feeImpact}
                action={c.action}
                status={c.status}
                reasonCodes={c.reasonCodes}
                feeRejected={c.feeRejected}
              />
            ))}
          </div>
          <div className="w-full mt-12 flex justify-between items-center">
            <Button variant="link" size="link" onClick={onClickGoBack}>
              {t("endStep.backToPortfolio")}
            </Button>
            <Button onClick={onClickUpdate}>
              {t("endStep.updatePortfolio")}
            </Button>
          </div>
        </>
      )}
      {!isLoading && !hasRecommendation && (
        <>
          <div className="mt-2 mb-8 text-3xl font-light">
            <span className="text-4xl">⚠️</span> {t("endStep.opsBadHappened")}
            {t("endStep.reviewPortfolio")}
          </div>
          {errors.length > 0 && (
            <ul className="mt-2 flex flex-col gap-2 text-center font-light">
              {errors.map((e, idx) => (
                <li key={idx}>
                  {(e.assetId?.symbol || e.assetClass) && (
                    <span className="font-medium">
                      {e.assetId?.symbol || e.assetClass}:{" "}
                    </span>
                  )}
                  {t(`endStep.error.${e.code}`, {
                    defaultValue: t("endStep.error.generic"),
                  })}
                </li>
              ))}
            </ul>
          )}
          <span
            className="mt-6 font-medium underline cursor-pointer"
            onClick={onClickGoBack}
          >
            {t("endStep.backToPortfolio")}
          </span>
        </>
      )}
    </div>
  );
};
