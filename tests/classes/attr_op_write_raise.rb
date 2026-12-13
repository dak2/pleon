class Tally
  attr_accessor :total

  def initialize
    @total = 10
  end

  def split(n)
    self.total /= n
  end
end

t = Tally.new
p t.split(5)
t.total /= 0
