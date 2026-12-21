import { PRICE_DECIMALS, roundDecimals } from "./precision";

export const timeout = (ms) => {
  return new Promise((resolve) => setTimeout(resolve, ms));
};

export { roundDecimals };

export const roundAmount = (a) => roundDecimals(a, 2);
export const roundPrice = (a) => roundDecimals(a, PRICE_DECIMALS);

export const replacer = (key, value) => {
  if (value instanceof Map) {
    return {
      dataType: "Map",
      value: Array.from(value.entries()), // or with spread: value: [...value]
    };
  } else {
    return value;
  }
};

export const mapValues = (obj, func) => {
  return Object.fromEntries(Object.entries(obj).map(([k, v]) => [k, func(v)]));
};

export const ignoreNullReplacer = (k, v) => v ?? undefined;
