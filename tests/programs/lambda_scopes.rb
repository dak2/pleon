class FnHolder
  def initialize
    @f = ->(x) { x + 1 }
  end

  def run_fn(x)
    @f.call(x)
  end
end

def apply_one(f)
  f.call(1)
end

def narrow_after_write
  y = nil #: Integer?
  y = 5
  puts y + 1
end

puts apply_one(->(x) { x + 1 })
puts FnHolder.new.run_fn(2)
narrow_after_write
y = 0
set = -> { y = 1 }
set.call
puts y
