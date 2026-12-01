// Handpicked formulas cover common inline, display, and nested layouts.
const compact = [
  "x",
  "42",
  "1+2",
  "x^2",
  "a-b=c",
  "x_i",
  "a_n^2",
  "y=mx+b",
  "(a+b)^2",
  "3.14r^2",
  "\\alpha+\\beta",
  "\\pi r^2",
  "\\sqrt{2}",
  "\\frac{1}{2}",
  "n\\ge 0",
  "x\\to 0",
  "E=mc^2",
  "x\\neq 0",
  "\\sin x",
  "\\log x",
  "a\\times b",
  "a\\pm b",
  "\\theta\\le\\pi",
  "\\infty",
];

const mixed = [
  "x^2+y^2=r^2",
  "\\frac{-b\\pm\\sqrt{b^2-4ac}}{2a}",
  "\\int_0^1 x^2\\,dx=\\frac{1}{3}",
  "\\sum_{k=1}^n k=\\frac{n(n+1)}{2}",
  "\\lim_{x\\to 0}\\frac{\\sin x}{x}=1",
  "\\sqrt[3]{x_1^2+x_2^2}",
  "\\left(\\frac{a+b}{c+d}\\right)^2",
  "\\alpha+\\beta\\le\\gamma",
  "\\left|\\frac{a-b}{c+d}\\right|",
  "e^{i\\pi}+1=0",
  "\\prod_{k=1}^{n}\\frac{1}{k}",
  "f(x)=\\log(1+x)",
  "s(t)=s_0+v_0t+\\frac{at^2}{2}",
  "\\cos^2\\theta+\\sin^2\\theta=1",
  "a^2+b^2=c^2",
  "\\sum_{j=0}^{m}r^j=\\frac{1-r^{m+1}}{1-r}",
  "\\int_{-\\pi}^{\\pi}\\cos x\\,dx=0",
  "\\frac{\\sqrt{x^2+y^2}}{\\sqrt{u^2+v^2}}",
  "x_i^2+x_{i+1}^2\\ge 0",
  "d=\\sqrt{(x_2-x_1)^2+(y_2-y_1)^2}",
  "\\left[\\frac{x^2}{a^2}+\\frac{y^2}{b^2}\\right]=1",
  "\\lim_{x\\to\\infty}\\frac{1}{x}=0",
  "\\frac{x^2-1}{x-1}=x+1",
  "\\frac{1}{a+b\\sqrt{c}}",
];

// Vary parameters within several structures to spread the workload across distinct inputs.
const dense = [];
for (let index = 2; index <= 17; index++) {
  mixed.push(
    "x_{" + index + "}^2+\\alpha x_{" + index + "}+\\beta=0",
    "\\sqrt[" + index + "]{a^2+b^2}+\\frac{x_{" + index + "}}{y^2}",
    "\\sum_{j=1}^{" + index + "}\\frac{1}{j^2}",
    "\\int_0^{" + index + "} \\left(\\sin x+\\cos x\\right)\\,dx",
  );
  const polynomial = Array.from({ length: 10 }, (_, term) =>
    (index + term) + "x^{" + (term + 1) + "}",
  ).join("+");
  dense.push(
    "p(x)=" + polynomial + "+\\frac{\\sqrt{a^2+b^2}}{1+x^{" + index + "}}",
    "\\sum_{j=1}^{" + index + "}\\frac{\\sqrt{j^2+\\alpha^2}+\\sqrt[3]{j^3+1}}{"
      + "\\left(\\frac{j^2+\\beta^2}{1+j}+\\frac{\\sqrt{j+1}}{1+j^2}\\right)^2}"
      + "+\\int_0^{" + index + "}\\frac{t^2+\\cos^2 t}{1+t^4}\\,dt",
  );
}

export const startupSource = mixed[1];

export const workloads = {
  compact: compact.map((source) => ({ source, displayMode: false })),
  mixed: mixed.map((source, index) => ({ source, displayMode: index % 2 !== 0 })),
  dense: dense.map((source, index) => ({ source, displayMode: index % 2 !== 0 })),
};
