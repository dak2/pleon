class OpPushBag
  attr_accessor :items

  def initialize
    @items = [1]
  end
end

b = OpPushBag.new
b.items <<= 2
