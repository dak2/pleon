module Conf
  @tag = "x"
  @level = bump

  def self.level
    @level
  end

  def self.bump
    @level += 1
  end

  def self.other
    1
  end
end

puts Conf.level
