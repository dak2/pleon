N = 10
SCALE = 2.5
DEBUG = false
M = (N + 1) * 2

def lit_total(x)
  x * N + M
end

def lit_scaled(x)
  return 0.0 if DEBUG
  x * SCALE
end

def lit_cells
  sum = 0
  N.times { |i| sum += i * N }
  sum
end

puts lit_total(3)
puts lit_scaled(4.0)
puts lit_cells
