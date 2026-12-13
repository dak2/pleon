syms = %w[a b].map(&:to_sym)
p syms[0] == :a
h = { a: 1, b: 2 }
p h[syms[1]]
p syms
