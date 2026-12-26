import React, { useEffect, useState } from "react";
import { useCollapse } from "react-collapsed";
import { Step, useAppStore } from "@/state/appStore";
import { InputNumber, InputNumberType } from "@components/core/inputNumber";
import {
  isWholeShares,
  useCurrentPortfolio,
  usePortfolioStore,
} from "@/state/portfolioStore";
import { Trans, useTranslation } from "react-i18next";
import { analyze } from "@/compute";
import { replacer } from "@utils/index.js";
import { Button } from "@/components/ui/button";

const amtDecimals = 2;

const buildProblemInput = (assets) => {
  return Object.values(assets).reduce(
    (as, a) => ({
      ...as,
      [a.symbol]: {
        symbol: a.symbol,
        target_weight: a.targetWeight / 100,
        shares: a.qty,
        price: a.price,
        is_whole_shares: isWholeShares(a.aclass),
        current_amount: a.amount,
      },
    }),
    {}
  );
};

export const InvestStep = ({
  useTaxEfficient,
  useWholeShares,
  useAllBudget,
  setUseTaxEfficient,
  setUseWholeShares,
  setUseAllBudget,
}) => {
  const [cash, setCash] = useState(0);
  const setAllocationFlowStep = useAppStore(
    (state) => state.setAllocationFlowStep
  );
  const { t } = useTranslation();
  const setBudget = usePortfolioStore((state) => state.setBudget);
  const pfolio = useCurrentPortfolio();

  const quoteCcy = pfolio?.quoteCcy || "";
  const totalAmount = pfolio?.totalAmount || 0;
  const assets = pfolio?.assets || {};
  const [solution, setSolution] = useState(null);
  const [isLoading, setIsLoading] = useState(true);

  // Money alone cannot move an asset held above a 0% target to its target:
  // reaching it takes a sale, which the tax efficient (buy-only) mode forbids.
  // The cash position is left out: it holds leftover cash after an allocation.
  const hasHeldZeroTarget = Object.values(assets).some(
    (a) => a.targetWeight === 0 && a.qty > 0 && a.symbol !== quoteCcy
  );
  const hasSuggestion = solution != null && Number(solution) !== 0;

  const handleButtonClick = () => {
    setCash(+Number(solution).toFixed(amtDecimals));
  };

  useEffect(() => {
    if (totalAmount === 0) return;
    if (hasHeldZeroTarget) {
      // The suggested amount would be meaningless: skip the analysis
      setIsLoading(false);
      return;
    }

    const solve = async () => {
      const as = buildProblemInput(assets);
      const sol = await analyze(as);
      console.debug(`solution=${JSON.stringify(sol, replacer)}`);
      setIsLoading(false);
      // 0 is a valid result: the portfolio is already on target
      if (sol != null) {
        setSolution(sol);
      }
    };

    solve();
  }, []);

  const { getCollapseProps, getToggleProps, isExpanded } = useCollapse();

  const onClickTaxEfficient = () => {
    setUseTaxEfficient(!useTaxEfficient);
  };

  const onClickWholeShares = () => {
    setUseWholeShares(!useWholeShares);
  };

  const onClickUseAllBudget = () => {
    setUseAllBudget(!useAllBudget);
  };

  const onClickGoBack = () => {
    setAllocationFlowStep({ step: Step.PORTFOLIO });
  };

  const onClickRunAllocation = () => {
    setBudget({ budget: cash });
    setAllocationFlowStep({ step: Step.END });
  };

  const isRunAllocationDisabled = cash + totalAmount <= 0;

  let i18nKey = "";

  if (totalAmount !== 0) {
    if (hasHeldZeroTarget) {
      i18nKey = useTaxEfficient
        ? "investStep.zeroTargetHeld"
        : "investStep.zeroTargetHeldWillSell";
    } else if (solution === null && isLoading) {
      i18nKey = "investStep.loading";
    } else if (solution === null) {
      // The analysis gave no result: show no suggestion
      i18nKey = "";
    } else if (Number(solution) !== 0) {
      i18nKey = "investStep.youShouldAllocateAmount";
    } else {
      i18nKey = "investStep.youAlreadyReachedTargetAllocation";
    }
  }

  return (
    <div className="w-full flex flex-col items-center">
      <div className="mt-2 mb-8 text-3xl font-light">
        {t("investStep.howMuchAllocate")}
      </div>
      <div className="w-full flex justify-center items-end">
        <div className="w-full">
          <InputNumber
            textSize="4rem"
            textAlign="text-right"
            type={InputNumberType.DECIMAL}
            value={cash}
            onChange={setCash}
            isValid={true}
            min={0}
            leadingNone={true}
          />
        </div>
        <div className="ml-2 pb-2 text-2xl font-light uppercase">
          {quoteCcy}
        </div>
      </div>
      <div className="mt-2 text-xl font-light">
        <Trans
          i18nKey={i18nKey}
          values={{
            solution: hasSuggestion
              ? (+Number(solution).toFixed(amtDecimals)).toLocaleString()
              : solution,
            quoteCcy: String(quoteCcy),
          }}
          components={[
            <span className="font-medium" />,
            <span className="uppercase" />,
          ]}
        />
        {hasSuggestion ? (
          <>
            <Button
              variant="link"
              className="p-0 pr-1"
              onClick={handleButtonClick}
            >
              {t("investStep.clickHere")}
            </Button>
            <span>{t("investStep.toInsertAmount")}</span>
          </>
        ) : null}
      </div>

      <div className="w-full flex flex-col gap-4 mt-20">
        <p className="text"></p>
        <div className="w-full flex flex-col gap-1 justify-start">
          <div
            className="w-full flex items-center cursor-pointer"
            onClick={onClickTaxEfficient}
          >
            <input
              id="tax-efficient-checkbox"
              type="checkbox"
              className="w-4 h-4 accent-neutral-500 cursor-pointer"
              checked={useTaxEfficient}
              onChange={onClickTaxEfficient}
            />
            <label
              htmlFor="#tax-efficient-checkbox"
              className="ml-2 cursor-pointer select-none"
            >
              <Trans
                i18nKey="investStep.taxEfficientAlgorithm"
                values={{
                  tax: t("investStep.taxEfficient"),
                }}
                components={[<span className="font-medium capitalize" />]}
              />
            </label>
          </div>
          <p className="text-sm font-light">
            <Trans
              i18nKey="investStep.taxEfficientInfo"
              values={{
                tax: t("investStep.taxEfficient"),
              }}
              components={[<span className="italic capitalize" />]}
            />
          </p>
        </div>
        <div className="w-full flex flex-col gap-1 justify-start">
          <div
            className="w-full flex items-center cursor-pointer"
            onClick={onClickUseAllBudget}
          >
            <input
              id="tax-efficient-checkbox"
              type="checkbox"
              className="w-4 h-4 accent-neutral-500 cursor-pointer"
              checked={useAllBudget}
              onChange={onClickUseAllBudget}
            />
            <label
              htmlFor="#tax-efficient-checkbox"
              className="ml-2 cursor-pointer select-none"
            >
              {t("investStep.allocate")}{" "}
              <span className="font-medium capitalize">
                {t("investStep.allBudget")}
              </span>
            </label>
          </div>
          <p className="text-sm font-light">
            <Trans
              i18nKey="investStep.allocateAllBudgetInfo"
              values={{
                message:
                  t("investStep.allocate") + " " + t("investStep.allBudget"),
              }}
              components={[<span className="italic capitalize" />]}
            />
          </p>
        </div>
        <div className="w-full flex flex-col gap-1 justify-start">
          <div
            className="w-full flex items-center cursor-pointer"
            onClick={onClickWholeShares}
          >
            <input
              id="tax-efficient-checkbox"
              type="checkbox"
              className="w-4 h-4 accent-neutral-500 cursor-pointer"
              checked={!useWholeShares}
              onChange={onClickWholeShares}
            />
            <label
              htmlFor="#tax-efficient-checkbox"
              className="ml-2 cursor-pointer select-none"
            >
              <Trans
                i18nKey="investStep.useFractionalShares"
                values={{
                  fractionalShares: t("investStep.fractionalShares"),
                }}
                components={[<span className="font-medium capitalize" />]}
              />
            </label>
          </div>
          <p className="text-sm font-light">
            <Trans
              i18nKey="investStep.useFractionalSharesInfo"
              values={{
                message: t("investStep.fractionalShares"),
              }}
              components={[<span className="italic capitalize" />]}
            />
          </p>
        </div>
      </div>

      <div className="w-full mt-6 flex items-center justify-between">
        <Button variant="link" size="link" onClick={onClickGoBack}>
          {t("common.goBack")}{" "}
        </Button>
        <Button
          onClick={onClickRunAllocation}
          disabled={isRunAllocationDisabled}
        >
          {t("investStep.runAllocation")}{" "}
        </Button>
      </div>
    </div>
  );
};
