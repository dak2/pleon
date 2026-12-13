LIMIT = 10
define_method(:dm_limit) { LIMIT }

define_method(:dm_zero) { 0 }

define_method(:dm_add) do |a, b|
  return a if b == 0
  a + b
end

define_method(:dm_greet) { |name| "hi #{name}" }

puts dm_zero
puts dm_add(1, 2)
puts dm_add(5, 0)
puts dm_greet("there")

puts dm_limit

class DmCounter
  def initialize
    @n = 3
  end

  define_method(:count) { @n }
  define_method(:twice) { count * 2 }
end

puts DmCounter.new.twice
