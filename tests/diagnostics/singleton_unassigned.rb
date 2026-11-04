module Conf
  @tag = "x"

  def self.level
    @level
  end

  def self.bump
    @level += 1
  end
end

puts Conf.level
