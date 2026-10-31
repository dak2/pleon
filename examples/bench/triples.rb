# Pythagorean triples with a + b + c <= limit: nested blocks, `next` and `break`.
def count_triples(limit)
  count = 0
  1.upto(limit) do |a|
    a.upto(limit) do |b|
      break if a + b > limit
      c2 = a * a + b * b
      c = b
      c += 1 while c * c < c2
      next if c * c != c2
      count += 1 if a + b + c <= limit
    end
  end
  count
end

puts count_triples(2000)
