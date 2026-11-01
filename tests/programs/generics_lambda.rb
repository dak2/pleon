def lam_wrap(v)
  f = ->() { v }
  f.call
end

def lam_apply(v, n)
  g = ->(k) { k + n } #: ^(Integer) -> Integer
  [v].size + g.call(1)
end

puts lam_wrap(3)
puts lam_wrap("s")
puts lam_apply(2.5, 4)
