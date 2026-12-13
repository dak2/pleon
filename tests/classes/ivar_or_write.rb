class Cache
  def initialize
    @name = nil
    @ready = false
    @memo = {}
    @slots = [nil, nil]
  end

  def name = @name ||= "cache"

  def ready
    @ready ||= @memo.size > 1
  end

  def square(n) = @memo[n] ||= n * n

  def slot(i)
    (@slots[i] ||= []) << i
  end

  def slots = @slots
end

c = Cache.new
p c.name, c.name
p c.ready
p c.square(3), c.square(3), c.square(4)
p c.ready
c.slot(0)
c.slot(0)
c.slot(3)
p c.slots
counts = { "z" => 5 }
%w[a b a].each { |w| counts[w] ||= 0 }
p counts
