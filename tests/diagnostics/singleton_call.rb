module Conf
  @level = 1
  @tag = Conf.bump.to_s

  def self.level
    @level
  end

  def self.bump
    @level += 1
  end
end

puts Conf.level
