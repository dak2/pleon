def tuple_divmod(a, b)
  return a / b, a % b
end

def tuple_tag(n)
  [n, "n#{n}", n.even?]
end
