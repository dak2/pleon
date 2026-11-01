class Tally
  def count
    yield 1
    0
  end
end

def count_it(c)
  c.count
end

puts count_it(Tally.new)
