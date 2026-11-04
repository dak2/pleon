STEPS = [-1, 0, 1]
SCALE = [0.5, 2.0]
LIMIT = 3

def ac_spread(x)
  total = 0
  STEPS.each { |d| total = total + x + d }
  total * LIMIT
end

def ac_scaled(x)
  SCALE[0] * x + SCALE[1]
end

def ac_grow
  STEPS.push(STEPS.size)
  STEPS.size
end

puts ac_spread(10)
puts ac_scaled(4.0)
puts ac_grow
puts STEPS.size
puts ac_spread(1)
