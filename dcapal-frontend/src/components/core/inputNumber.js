import classNames from "classnames";
import React, { useEffect, useRef, useState } from "react";
import { Input } from "@/components/ui/input";
import { roundDecimals } from "@utils/precision";

export const InputNumberType = Object.freeze({
  INTEGRAL: 0,
  DECIMAL: 1,
});

const handleFocus = (event) => {
  setTimeout(() => event.target.select(), 0);
};

export const InputNumber = ({
  type,
  value,
  onChange,
  isValid,
  textAlign,
  min,
  max,
  step,
  textSize,
  leadingNone,
  maxDecimals,
}) => {
  const [state, setState] = useState(value || value === 0 ? value : "");
  // Whether the text was edited since the last blur: focusing and leaving a
  // field must not rewrite (and sync) the stored value
  const isEdited = useRef(false);

  useEffect(() => {
    setState(value || value === 0 ? value : "");
  }, [value]);

  const handleChange = (e) => {
    isEdited.current = true;
    setState(e.target.value);
  };

  const handleOnBlur = (e) => {
    if (!isEdited.current) return;
    isEdited.current = false;

    let newValue = e.target.value;
    if (type === InputNumberType.INTEGRAL && newValue.startsWith("0")) {
      newValue = newValue.substr(1);
    }

    if (newValue === "") {
      newValue = null;
    } else if (type === InputNumberType.DECIMAL) {
      newValue = parseFloat(newValue);
    } else {
      newValue = parseInt(newValue);
    }

    if (newValue === NaN || newValue < min || newValue > max) {
      newValue = null;
    }

    // Round to the field's precision, and show the rounded value even when it
    // equals the stored one and so would not trigger the effect above.
    if (maxDecimals != null && newValue != null) {
      newValue = roundDecimals(newValue, maxDecimals);
      setState(newValue);
    }

    onChange(newValue);
  };

  const placeholder = type === InputNumberType.INTEGRAL ? "0" : "0.0";

  return (
    <Input
      style={{
        fontSize: textSize ? `${textSize}` : "unset",
      }}
      className={classNames(`${textAlign}`, {
        "border-destructive focus-visible:outline-destructive": !isValid,
        "leading-none": leadingNone,
        "leading-normal": !leadingNone,
      })}
      placeholder={placeholder}
      type={"number"}
      value={state}
      onChange={handleChange}
      onBlur={handleOnBlur}
      onFocus={handleFocus}
      min={min}
      max={max}
      step={step ? step : "any"}
    />
  );
};
