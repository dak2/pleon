require_relative "require/tuple_lib"

q, r = tuple_divmod(17, 5)
puts q
puts r
sum = 0
i = 1
while i <= 100
  q, r = tuple_divmod(1000, i)
  sum += q + r
  i += 1
end
puts sum
p tuple_tag(3)
