import React from "react";
import { useMediaQuery } from "@react-hook/media-query";
import { useCurrentPortfolio, usePortfolioStore } from "@/state/portfolioStore";

import { InputNumber, InputNumberType } from "@components/core/inputNumber";
import { WEIGHT_DECIMALS, formatPrice } from "@utils/precision";
import { MEDIA_SMALL } from "@app/config";
import { useCollapse } from "react-collapsed";
import classNames from "classnames";
import { TransactionFees } from "./transactionFees";
import { useTranslation } from "react-i18next";
import { ResponsiveHelpIcon } from "@components/core/helpIcon";

import CLOSE_SVG from "@images/icons/close-menu.svg";

const GainBadge = ({ gain, i18n }) => {
  const sign = gain > 0 ? "+" : "";
  const colorClass =
    gain > 0
      ? "text-green-600"
      : gain < 0
        ? "text-red-600"
        : "text-neutral-500";

  return (
    <span className={classNames("text-sm font-medium", colorClass)}>
      ({sign}
      {gain.toLocaleString(i18n.language, {
        minimumFractionDigits: 2,
        maximumFractionDigits: 2,
      })}
      %)
    </span>
  );
};

/** Displays one portfolio asset and its editable allocation values. */
export const AssetCard = ({
  symbol,
  name,
  aclass,
  price,
  qty,
  weight,
  targetWeight,
  isValidTargetWeight,
  averageBuyPrice,
  ...props
}) => {
  const { t, i18n } = useTranslation();
  const quoteCcy = useCurrentPortfolio()?.quoteCcy || "";
  const removeAsset = usePortfolioStore((state) => state.removeAsset);
  const isMobile = !useMediaQuery(MEDIA_SMALL);
  const { getCollapseProps, getToggleProps, isExpanded } = useCollapse();

  const priceFmt = {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  };

  const onClickDelete = () => {
    removeAsset({ symbol: symbol });
  };

  const effectiveABP = averageBuyPrice || price;
  const hasQty = qty > 0;
  const gain =
    hasQty && effectiveABP > 0
      ? ((price - effectiveABP) / effectiveABP) * 100
      : 0;

  return (
    <div
      data-testid="asset-card"
      data-symbol={symbol}
      className="relative w-full max-w-[36rem] flex flex-col my-2 first:mt-0 px-3 pt-2 pb-3 shadow-md ring-1 ring-black/5 rounded-md bg-white"
    >
      <button
        type="button"
        aria-label={`Remove ${symbol}`}
        className="absolute flex justify-center items-center w-8 h-8 -right-4 -top-3.5 rounded-full bg-neutral-500 hover:bg-neutral-600 active:bg-neutral-800 cursor-pointer"
        onClick={onClickDelete}
      >
        <img className="w-3/5" alt="" src={CLOSE_SVG} />
      </button>
      <div className="mb-2 flex items-center justify-between">
        <div className="min-w-0 flex flex-col">
          <div className="text-lg truncate font-medium capitalize" title={name}>
            {name}
          </div>
          <div className="text-sm font-light uppercase">{symbol}</div>
        </div>
        <div className="grow flex items-center justify-end">
          <div className="whitespace-nowrap ml-4 py-1 px-2 bg-green-800 text-green-50 font-semibold rounded-md">
            {weight.toLocaleString(i18n.language, {
              minimumFractionDigits: 1,
              maximumFractionDigits: 1,
            })}{" "}
            %
          </div>
        </div>
      </div>
      {isMobile && (
        <div className="flex flex-col">
          <div className="flex items-center py-2">
            <div className="min-w-[6rem] max-w-[6rem] mr-2 font-light text-xs">
              {t("assetCard.amount")}
            </div>
            <div className="uppercase text-sm">{quoteCcy}</div>
            <div className="ml-1 text-sm">
              {(price * qty).toLocaleString(i18n.language, priceFmt)}
            </div>
            {hasQty && (
              <div className="ml-1">
                <GainBadge gain={gain} i18n={i18n} />
              </div>
            )}
          </div>
          <div className="flex items-center py-2">
            <div className="min-w-[6rem] max-w-[6rem] mr-2 font-light text-xs">
              {t("assetCard.price")}
            </div>
            <div className="uppercase text-sm">{quoteCcy}</div>
            <div className="ml-1 text-sm">
              {formatPrice(price, i18n.language)}
            </div>
          </div>
          <div className="flex items-center h-12">
            <div className="min-w-[6rem] max-w-[6rem] mr-2 font-light text-xs">
              {t("assetCard.quantity")}
            </div>
            <div className="grow">
              <InputNumber
                textAlign={"text-right"}
                type={InputNumberType.DECIMAL}
                value={qty}
                onChange={props.setQty}
                isValid={true}
                min={0}
              />
            </div>
          </div>
          {hasQty && (
            <div className="flex items-center h-12">
              <div className="min-w-[6rem] max-w-[6rem] mr-2 font-light text-xs flex items-center gap-1">
                {t("assetCard.averageBuyPrice")}
                <ResponsiveHelpIcon
                  title={t("assetCard.averageBuyPrice")}
                  tooltip={t("assetCard.averageBuyPriceTooltip")}
                  isMobile={true}
                />
              </div>
              <div className="grow">
                <InputNumber
                  textAlign={"text-right"}
                  type={InputNumberType.DECIMAL}
                  value={averageBuyPrice ?? price}
                  onChange={props.setAverageBuyPrice}
                  isValid={true}
                  min={0}
                />
              </div>
            </div>
          )}
          <div className="flex items-center h-12">
            <div className="min-w-[6rem] max-w-[6rem] font-light text-xs">
              {t("assetCard.targetWeight")} (%)
            </div>
            <div className="grow ml-2">
              <InputNumber
                textAlign={"text-right"}
                type={InputNumberType.DECIMAL}
                value={targetWeight}
                onChange={props.setTargetWeight}
                maxDecimals={WEIGHT_DECIMALS}
                isValid={isValidTargetWeight}
                min={0}
                max={100}
              />
            </div>
          </div>
        </div>
      )}
      {!isMobile && (
        <div className="flex justify-between items-start">
          <div className="flex flex-col">
            <div className="flex items-center h-6">
              <div className="w-12 mr-2 font-light text-xs">
                {t("assetCard.amount")}
              </div>
              <div className="uppercase text-sm">{quoteCcy}</div>
              <div className="ml-1 text-sm">
                {(price * qty).toLocaleString(i18n.language, priceFmt)}
              </div>
              {hasQty && (
                <div className="ml-1">
                  <GainBadge gain={gain} i18n={i18n} />
                </div>
              )}
            </div>
            <div className="flex items-center h-12">
              <div className="w-12 mr-2 font-light text-xs">
                {t("assetCard.quantity")}
              </div>
              <div className="w-40">
                <InputNumber
                  textAlign={"text-left"}
                  type={InputNumberType.DECIMAL}
                  value={qty}
                  onChange={props.setQty}
                  isValid={true}
                  min={0}
                />
              </div>
            </div>
            <div className="flex items-center h-6">
              <div className="w-12 mr-2 font-light text-xs">
                {t("assetCard.price")}
              </div>
              <div className="uppercase text-sm">{quoteCcy}</div>
              <div className="ml-1 text-sm">
                {formatPrice(price, i18n.language)}
              </div>
            </div>
            {hasQty && (
              <div className="flex items-center h-12 mt-1">
                <div className="w-12 mr-2 font-light text-xs flex items-center gap-1">
                  {t("assetCard.averageBuyPrice")}
                  <ResponsiveHelpIcon
                    title={t("assetCard.averageBuyPrice")}
                    tooltip={t("assetCard.averageBuyPriceTooltip")}
                    isMobile={false}
                  />
                </div>
                <div className="w-40">
                  <InputNumber
                    textAlign={"text-left"}
                    type={InputNumberType.DECIMAL}
                    value={averageBuyPrice ?? price}
                    onChange={props.setAverageBuyPrice}
                    isValid={true}
                    min={0}
                  />
                </div>
              </div>
            )}
          </div>
          <div className="flex items-center mr-2 h-12">
            <div className="font-light text-xs">
              {t("assetCard.targetWeight")}
            </div>
            <div className="w-28 ml-2">
              <InputNumber
                textAlign={"text-right"}
                type={InputNumberType.DECIMAL}
                value={targetWeight}
                onChange={props.setTargetWeight}
                maxDecimals={WEIGHT_DECIMALS}
                isValid={isValidTargetWeight}
                min={0}
                max={100}
                step=".000001"
              />
            </div>
            <div className="ml-1">%</div>
          </div>
        </div>
      )}
      <div className="w-full mt-4 flex flex-col gap-3">
        <button
          type="button"
          data-testid="transaction-fees"
          className="inline-flex self-start appearance-none border-0 bg-transparent p-0 text-left gap-1 items-center font-light text-xs cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
          {...getToggleProps()}
        >
          <span
            className={classNames("transition-transform", {
              "rotate-90": isExpanded,
            })}
          >
            {">"}
          </span>
          <span>{t("assetCard.transactionFees")}</span>
        </button>
        <div
          className="w-full flex flex-col gap-1 justify-start text-sm"
          {...getCollapseProps()}
        >
          <TransactionFees asset={symbol} />
        </div>
      </div>
    </div>
  );
};
