class CboLog
  @items = []
  total = 0
  step = 2
  [1, 2, 3].each { |i| total += i * step }
  @items << total
  @items << step
  step += 1
  @items << total + step
  [1, 2].each { |i| @items << i + total }
  @items << 7
  @items << 8

  def self.items = @items
end

p CboLog.items
