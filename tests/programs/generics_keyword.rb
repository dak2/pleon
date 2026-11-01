def kw_pick(b: 0, a:)
  a
end

def kw_opt(x, y = x)
  y
end

puts kw_pick(b: 1, a: "x")
puts kw_pick(a: 2.5)
puts kw_opt("a", "z")
puts kw_opt(1)
