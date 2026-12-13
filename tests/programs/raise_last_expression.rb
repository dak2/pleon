def positive(x)
  return x if x > 0
  raise ArgumentError, "not positive"
end

puts positive(1)
positive(0)
