class CbbLate
  def self.bump = @count += 1

  [1, 2].each { bump }
  @count = 0
end
