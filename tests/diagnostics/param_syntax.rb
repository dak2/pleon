def yield_default(a = yield)
  a
end

k = 1
opt(1, **{}, r: "x")
opt(1, k:, r: "x")
