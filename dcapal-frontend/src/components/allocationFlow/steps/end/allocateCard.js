import { useMediaQuery } from "@react-hook/media-query";
import React from "react";
import { MEDIA_SMALL } from "@app/config";
import { UNALLOCATED_CASH } from "./allocationView";
import { roundAmount, roundDecimals } from "@utils/index.js";
import { formatPrice } from "@utils/precision";
import { ACLASS, useCurrentPortfolio } from "@/state/portfolioStore";
import { useTranslation } from "react-i18next";

const amtFmt = {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
};

const priceFmt = {
  minimumFractionDigits: 2,
  maximumFractionDigits: 4,
};

const weightFmt = {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
};

const feeImpactFmt = {
  minimumFractionDigits: 1,
  maximumFractionDigits: 4,
};

export const AllocateCard = ({
  symbol,
  name,
  aclass,
  qty,
  price,
  amount,
  oldAmount,
  weight,
  oldWeight,
  targetWeight,
  tradeQty,
  fee,
  feeImpact,
  action,
  status,
  reasonCodes,
  feeRejected,
}) => {
  const { t, i18n } = useTranslation();
  const quoteCcy = useCurrentPortfolio()?.quoteCcy || "";
  const isMobile = !useMediaQuery(MEDIA_SMALL);

  const diffAmount = (amount || 0) - (oldAmount || 0);
  const diffSign = diffAmount === 0 ? " " : diffAmount > 0 ? "+" : "-";
  const diffAmountTxt = Math.abs(diffAmount).toLocaleString(
    i18n.language,
    priceFmt
  );

  const isBlocked = status === "blocked" || action === "blocked";
  const actionIcon = isBlocked
    ? "⚠️"
    : tradeQty > 0
      ? "📈"
      : tradeQty < 0
        ? "📉"
        : "🏦";

  const amountFees = fee || 0;

  // Sales carry no optimizer fee, so the broker's fee on a sale is unknown:
  // show that it is not estimated instead of a misleading zero
  const isSell = tradeQty < 0;
  const notEstimated = t("endStep.notEstimated");

  const bgColor =
    diffAmount > 0
      ? "bg-green-800"
      : diffAmount < 0
        ? "bg-red-300"
        : "bg-neutral-500";

  const textColor =
    diffAmount > 0
      ? "text-green-50"
      : diffAmount < 0
        ? "text-red-800"
        : "text-white";

  const diffAmountClass = `ml-4 py-1 px-2 whitespace-nowrap ${bgColor} ${textColor} font-semibold rounded-md`;

  if (name === UNALLOCATED_CASH) {
    return (
      <div className="w-full max-w-[36rem] flex flex-col my-1 first:mt-0 px-3 pt-2 pb-3 shadow-md ring-1 ring-black/5 rounded-md bg-white">
        <div className="mb-2 flex justify-between items-center">
          <div className="min-w-0 flex flex-col">
            <div
              className="text-lg truncate font-medium capitalize"
              title={name}
            >
              {name}
            </div>
            <div className="text-sm font-light uppercase">{symbol}</div>
          </div>
          <div className={diffAmountClass}>
            <span className="mr-1">{diffSign}</span>
            {diffAmountTxt}
            <span className="ml-1 uppercase">{quoteCcy}</span>
          </div>
        </div>
        <p className="font-light text-center">
          💰 <span className="italic">{t("endStep.leftBudget")}</span>
        </p>
      </div>
    );
  } else {
    return (
      <div className="w-full max-w-[36rem] flex flex-col my-1 first:mt-0 px-3 pt-2 pb-3 shadow-md ring-1 ring-black/5 rounded-md bg-white">
        <div className="mb-2 flex justify-between items-center">
          <div className="min-w-0 flex flex-col">
            <div
              className="text-lg truncate font-medium capitalize"
              title={name}
            >
              {name}
            </div>
            <div className="text-sm font-light uppercase">{symbol}</div>
          </div>
          <div className={diffAmountClass}>
            <span className="mr-1">{diffSign}</span>
            {diffAmountTxt}
            <span className="ml-1 uppercase">{quoteCcy}</span>
          </div>
        </div>
        {qty >= 0 && (
          <div className="flex gap-1 px-3 py-2 mt-[5px] rounded-md bg-blue-100/50">
            <span>{actionIcon}</span>
            {tradeQty > 0 && (
              <span className="font-light">
                {t("endStep.buy")} {roundDecimals(tradeQty, 6)}{" "}
                <span className="uppercase">{symbol}</span> @ {price}{" "}
                <span className="uppercase">{quoteCcy}</span>
              </span>
            )}
            {tradeQty < 0 && (
              <span className="font-light">
                {t("endStep.sell")} {roundDecimals(-tradeQty, 6)}{" "}
                <span className="uppercase">{symbol}</span> @ {price}{" "}
                <span className="uppercase">{quoteCcy}</span>
              </span>
            )}
            {isBlocked && (
              <span className="font-light italic">{t("endStep.blocked")}</span>
            )}
            {tradeQty === 0 && !isBlocked && (
              <span className="font-light italic">
                {aclass === ACLASS.CRYPTO
                  ? t("endStep.nothingToTradeHodl")
                  : t("endStep.nothingToTradeHold")}
              </span>
            )}
          </div>
        )}
        {reasonCodes?.length > 0 && (
          <ul
            className="flex flex-col gap-1 px-3 py-2 mt-[5px] rounded-md bg-amber-100/60"
            aria-label={t("endStep.reasonsLabel")}
          >
            {reasonCodes.map((code) => (
              <li key={code} className="font-light italic">
                {t(`endStep.reason.${code}`)}
              </li>
            ))}
          </ul>
        )}
        {qty < 0 && symbol === quoteCcy && (
          <div className="flex gap-1 px-3 py-2 mt-[5px] rounded-md bg-blue-100/50">
            <span>💰</span>
            <span className="font-light italic">{t("endStep.leftBudget")}</span>
          </div>
        )}
        <p className="px-2 my-3 border border-gray-200/50" />
        <div className="flex flex-col gap-1">
          {isMobile && (
            <div className="flex flex-col justify-between items-start">
              <div className="w-full flex items-center justify-between">
                <div className="min-w-[5.5rem] mr-2 font-light text-xs">
                  {t("endStep.currentAmount")}
                </div>
                <p className="uppercase">
                  {oldAmount.toLocaleString(i18n.language, amtFmt)} {quoteCcy}
                </p>
              </div>
              <div className="w-full flex items-center justify-between">
                <div className="min-w-[5.5rem] mr-2 font-light text-xs">
                  {t("endStep.newAmount")}
                </div>
                <p className="uppercase">
                  {amount.toLocaleString(i18n.language, amtFmt)} {quoteCcy}
                </p>
              </div>
              <div className="w-full flex items-center justify-between">
                <div className="min-w-[5.5rem] mr-2 font-light text-xs">
                  {t("endStep.currentWeight")}
                </div>
                <p>{oldWeight.toLocaleString(i18n.language, weightFmt)} %</p>
              </div>
              <div className="w-full flex items-center justify-between">
                <div className="min-w-[5.5rem] mr-2 font-light text-xs">
                  {t("endStep.newWeight")}
                </div>
                <p>{weight.toLocaleString(i18n.language, weightFmt)} %</p>
              </div>
              <div className="w-full flex items-center justify-between">
                <div className="min-w-[5.5rem] mr-2 font-light text-xs">
                  {t("endStep.targetWeight")}
                </div>
                <p>{targetWeight.toLocaleString(i18n.language, weightFmt)} %</p>
              </div>
              <div className="w-full flex items-center justify-between">
                <div className="min-w-[5.5rem] mr-2 font-light text-xs">
                  {t("endStep.fees")}
                </div>
                <p className={isSell ? "" : "uppercase"}>
                  {isSell
                    ? notEstimated
                    : `${amountFees.toLocaleString(i18n.language, amtFmt)} ${quoteCcy}`}
                </p>
              </div>
              <div className="w-full flex items-center justify-between">
                <div className="min-w-[5.5rem] mr-2 font-light text-xs">
                  {t("endStep.feeImpact")}
                </div>
                <p>
                  {isSell
                    ? notEstimated
                    : `${feeImpact.toLocaleString(i18n.language, feeImpactFmt)} %`}
                </p>
              </div>
            </div>
          )}
          {!isMobile && (
            <div className="flex justify-between items-start">
              <div className="flex flex-col">
                <div className="flex items-center">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs">
                    {t("endStep.currentWeight")}
                  </div>
                  <span>
                    {oldWeight.toLocaleString(i18n.language, weightFmt)} %
                  </span>
                </div>
                <div className="flex items-center">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs">
                    {t("endStep.currentAmount")}
                  </div>
                  <span className="uppercase">
                    {oldAmount.toLocaleString(i18n.language, amtFmt)} {quoteCcy}
                  </span>
                </div>
                <div className="flex items-center">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs">
                    {t("endStep.targetWeight")}
                  </div>
                  <div>
                    {targetWeight.toLocaleString(i18n.language, weightFmt)} %
                  </div>
                </div>
                <div className="flex items-center">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs">
                    {t("endStep.fees")}
                  </div>
                  <span className={isSell ? "" : "uppercase"}>
                    <div>
                      {isSell
                        ? notEstimated
                        : `${amountFees.toLocaleString(i18n.language, amtFmt)} ${quoteCcy}`}
                    </div>
                  </span>
                </div>
              </div>
              <div className="flex flex-col">
                <div className="flex items-center mr-2">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs">
                    {t("endStep.newWeight")}
                  </div>
                  <span className="grow text-right">
                    {weight.toLocaleString(i18n.language, weightFmt)} %
                  </span>
                </div>
                <div className="flex items-center mr-2">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs">
                    {t("endStep.newAmount")}
                  </div>
                  <span className="grow uppercase text-right">
                    {amount.toLocaleString(i18n.language, amtFmt)} {quoteCcy}
                  </span>
                </div>
                <div className="flex items-center mr-2">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs text-white/0">
                    {t("endStep.spacer")}
                  </div>
                  <span className="grow uppercase text-right text-white/0">
                    {t("endStep.spacer")}
                  </span>
                </div>
                <div className="flex items-center mr-2">
                  <div className="min-w-[5.75rem] mr-2 font-light text-xs">
                    {t("endStep.feeImpact")}
                  </div>
                  <span className="grow text-right">
                    {isSell
                      ? notEstimated
                      : `${feeImpact.toLocaleString(i18n.language, feeImpactFmt)} %`}
                  </span>
                </div>
              </div>
            </div>
          )}
          {/* Buy that the optimizer dropped because of its fee impact */}
          {feeRejected && (
            <div className="flex gap-1 px-3 py-2 mt-[5px] rounded-md bg-gray-200/50">
              <span>ℹ️</span>
              <span className="font-light italic">
                {t("endStep.shouldHave")} {t("endStep.bought")}{" "}
                {roundDecimals(feeRejected.quantity, 6)}{" "}
                <span className="uppercase">{symbol}</span> @{" "}
                {formatPrice(price, i18n.language)}{" "}
                <span className="uppercase">{quoteCcy}</span> (
                {roundAmount(feeRejected.amount).toLocaleString(
                  i18n.language,
                  amtFmt
                )}{" "}
                <span className="uppercase">{quoteCcy}</span>){" "}
                {t("endStep.butWouldHavePaid")}{" "}
                {feeRejected.fee.toLocaleString(i18n.language, amtFmt)}{" "}
                <span className="uppercase">{quoteCcy}</span>{" "}
                {t("endStep.worthOfFees")} (
                {feeRejected.feeImpact.toLocaleString(
                  i18n.language,
                  feeImpactFmt
                )}
                % {t("endStep.impact")})
              </span>
            </div>
          )}
        </div>
      </div>
    );
  }
};
